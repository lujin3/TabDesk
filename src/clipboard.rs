//! 文本剪贴板重定向（CLIPRDR），多标签共享一个本地剪贴板。
//!
//! 为什么不用 IronRDP 内置的 native 后端：内置后端是「一个会话一个
//! OS 剪贴板监听」，多标签时每个会话都会监听同一个本地剪贴板、
//! 互相宣布和回写，行为不可控（macOS 上内置的还是 stub）。
//! 这里自己实现一个只支持文本的 `CliprdrBackend`，所有会话共享
//! 一个 [`ClipboardHub`]，规则只有一条：
//!
//! **本地剪贴板只和当前标签同步。**
//!
//! - 本地复制：只向当前标签宣布（SendInitiateCopy），后台标签不打扰；
//!   切到另一个标签时，把当前本地文本重新宣布给它。
//! - 远程复制：当前标签的立刻取回并写入本地剪贴板；后台标签的只记下
//!   「有待取的文本」，切到该标签时再取回写入本地。
//! - 远程写入本地的文本不会被当成本地新复制再宣布回去（回声抑制靠
//!   hub 里记录的 `last_local_text`：轮询发现本地文本与记录一致就不宣布）。
//!
//! 本地一侧用 arboard 读写文本；本地变化靠主循环轮询（见 main.rs），
//! 因为 arboard 没有跨平台的变化通知。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use ironrdp::client::rdp::RdpInputSender;
use ironrdp::cliprdr::backend::{ClipboardMessage, CliprdrBackend, CliprdrBackendFactory};
use ironrdp::cliprdr::pdu::{
    ClipboardFormat, ClipboardFormatId, ClipboardGeneralCapabilityFlags, FileContentsRequest,
    FileContentsResponse, FormatDataRequest, FormatDataResponse, LockDataId,
    OwnedFormatDataResponse,
};
use ironrdp::core::impl_as_any;

fn text_formats() -> Vec<ClipboardFormat> {
    vec![
        ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT),
        ClipboardFormat::new(ClipboardFormatId::CF_TEXT),
    ]
}

/// 从远程提供的格式列表里挑文本格式，优先 Unicode。
fn pick_text_format(formats: &[ClipboardFormat]) -> Option<ClipboardFormatId> {
    let mut fallback = None;
    for format in formats {
        if format.id() == ClipboardFormatId::CF_UNICODETEXT {
            return Some(format.id());
        }
        if format.id() == ClipboardFormatId::CF_TEXT {
            fallback = Some(format.id());
        }
    }
    fallback
}

#[derive(Default)]
struct HubState {
    /// 当前标签 id；只有它和本地剪贴板同步。
    active_tab: Option<u64>,
    /// 每个已连接会话的剪贴板消息发送端（按标签 id）。
    senders: HashMap<u64, RdpInputSender>,
    /// 后台标签远程复制了文本、等切过去再取：标签 id -> 格式。
    pending_remote: HashMap<u64, ClipboardFormatId>,
    /// 最近已知的本地文本（本地复制的、或远程写回的都记在这里）。
    /// None = 本地剪贴板没有文本 / 还没读过。
    last_local_text: Option<String>,
    /// 是否已经读过一次本地剪贴板（首次读只建基线，不宣布）。
    baseline_done: bool,
}

/// 所有标签共享的剪贴板协调器。克隆 Arc 给每个会话的后端和主循环。
#[derive(Clone, Default)]
pub struct ClipboardHub {
    state: Arc<Mutex<HubState>>,
}

impl std::fmt::Debug for ClipboardHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClipboardHub").finish_non_exhaustive()
    }
}

impl ClipboardHub {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HubState> {
        self.state.lock().expect("clipboard hub poisoned")
    }

    /// 会话启动时登记它的发送端（重连时新会话重新登记）。
    pub fn register(&self, tab_id: u64, sender: RdpInputSender) {
        self.lock().senders.insert(tab_id, sender);
    }

    /// 会话断开/标签关闭时注销，不再向它宣布本地剪贴板。
    pub fn unregister(&self, tab_id: u64) {
        let mut state = self.lock();
        state.senders.remove(&tab_id);
        state.pending_remote.remove(&tab_id);
        if state.active_tab == Some(tab_id) {
            state.active_tab = None;
        }
    }

    /// 切换当前标签：新标签若有待取的远程文本就取回；
    /// 否则把当前本地文本宣布给它，这样切过去就能直接粘贴。
    pub fn set_active(&self, tab_id: Option<u64>) {
        let message = {
            let mut state = self.lock();
            state.active_tab = tab_id;
            let Some(tab_id) = tab_id else {
                return;
            };
            let Some(sender) = state.senders.get(&tab_id).cloned() else {
                return;
            };
            if let Some(format) = state.pending_remote.remove(&tab_id) {
                Some((sender, ClipboardMessage::SendInitiatePaste(format)))
            } else if state.last_local_text.is_some() {
                Some((sender, ClipboardMessage::SendInitiateCopy(text_formats())))
            } else {
                None
            }
        };
        if let Some((sender, message)) = message {
            let _ = sender.send_clipboard(message);
        }
    }

    /// 主循环轮询到本地文本变化时调用（`None` = 本地没有文本了）。
    /// 首次调用只建基线；之后只向当前标签宣布。
    pub fn local_text_changed(&self, text: Option<String>) {
        let message = {
            let mut state = self.lock();
            if !state.baseline_done {
                state.baseline_done = true;
                state.last_local_text = text;
                return;
            }
            if state.last_local_text == text {
                return; // 没变，或是远程刚写回本地的回声
            }
            let has_text = text.is_some();
            state.last_local_text = text;
            let sender = state
                .active_tab
                .and_then(|tab_id| state.senders.get(&tab_id).cloned());
            sender.map(|sender| {
                let formats = if has_text { text_formats() } else { Vec::new() };
                (sender, ClipboardMessage::SendInitiateCopy(formats))
            })
        };
        if let Some((sender, message)) = message {
            let _ = sender.send_clipboard(message);
        }
    }

    /// 当前已知的本地文本（远程请求格式数据时用）。
    fn local_text(&self) -> Option<String> {
        self.lock().last_local_text.clone()
    }

    /// 远程复制了文本：当前标签立刻取，后台标签记待取。
    /// 返回要立刻发送的取数据消息（如果有）。
    fn remote_copied(&self, tab_id: u64, format: ClipboardFormatId) -> bool {
        let mut state = self.lock();
        if state.active_tab == Some(tab_id) {
            true
        } else {
            state.pending_remote.insert(tab_id, format);
            false
        }
    }

    /// 远程文本已取回：记为本地文本（抑制回声），调用方负责写 OS 剪贴板。
    fn remote_text_received(&self, text: String) {
        let mut state = self.lock();
        state.baseline_done = true;
        state.last_local_text = Some(text);
    }

    /// 给某个会话建剪贴板后端工厂（传给 RdpClient）。
    pub fn backend_factory(
        &self,
        tab_id: u64,
        sender: RdpInputSender,
    ) -> Box<dyn CliprdrBackendFactory + Send> {
        Box::new(TextBackendFactory {
            hub: self.clone(),
            tab_id,
            sender,
        })
    }
}

struct TextBackendFactory {
    hub: ClipboardHub,
    tab_id: u64,
    sender: RdpInputSender,
}

impl CliprdrBackendFactory for TextBackendFactory {
    fn build_cliprdr_backend(&self) -> Box<dyn CliprdrBackend> {
        Box::new(TextBackend {
            hub: self.hub.clone(),
            tab_id: self.tab_id,
            sender: self.sender.clone(),
            // 最近一次向远程请求文本用的格式，收到数据时按它解码。
            requested_format: None,
        })
    }
}

#[derive(Debug)]
struct TextBackend {
    hub: ClipboardHub,
    tab_id: u64,
    sender: RdpInputSender,
    requested_format: Option<ClipboardFormatId>,
}

impl_as_any!(TextBackend);

impl TextBackend {
    fn send(&self, message: ClipboardMessage) {
        if self.sender.send_clipboard(message).is_err() {
            tracing::debug!("clipboard message dropped: session closed");
        }
    }
}

impl CliprdrBackend for TextBackend {
    fn temporary_directory(&self) -> &str {
        // 只支持文本，不传文件，这个目录不会被用到。
        ".tabdesk-clipboard"
    }

    fn client_capabilities(&self) -> ClipboardGeneralCapabilityFlags {
        ClipboardGeneralCapabilityFlags::empty()
    }

    fn on_ready(&mut self) {}

    fn on_request_format_list(&mut self) {
        // 通道就绪时若本标签是当前标签且本地有文本，宣布一次，
        // 这样连上就能直接在远程粘贴本地复制的内容。
        let is_active = self.hub.lock().active_tab == Some(self.tab_id);
        if is_active && self.hub.local_text().is_some() {
            self.send(ClipboardMessage::SendInitiateCopy(text_formats()));
        }
    }

    fn on_process_negotiated_capabilities(
        &mut self,
        _capabilities: ClipboardGeneralCapabilityFlags,
    ) {
    }

    fn on_remote_copy(&mut self, available_formats: &[ClipboardFormat]) {
        let Some(format) = pick_text_format(available_formats) else {
            return;
        };
        if self.hub.remote_copied(self.tab_id, format) {
            self.requested_format = Some(format);
            self.send(ClipboardMessage::SendInitiatePaste(format));
        }
    }

    fn on_format_data_request(&mut self, request: FormatDataRequest) {
        let response = match self.hub.local_text() {
            Some(text) if request.format == ClipboardFormatId::CF_UNICODETEXT => {
                OwnedFormatDataResponse::new_unicode_string(&text)
            }
            Some(text) if request.format == ClipboardFormatId::CF_TEXT => {
                OwnedFormatDataResponse::new_string(&text)
            }
            _ => OwnedFormatDataResponse::new_error(),
        };
        self.send(ClipboardMessage::SendFormatData(response));
    }

    fn on_format_data_response(&mut self, response: FormatDataResponse<'_>) {
        if response.is_error() {
            tracing::debug!("remote clipboard format data request failed");
            return;
        }
        let text = if self.requested_format == Some(ClipboardFormatId::CF_TEXT) {
            response.to_string()
        } else {
            response.to_unicode_string()
        };
        match text {
            Ok(text) => {
                // 先记 hub 再写 OS 剪贴板，轮询看到同样的文本不会回声宣布。
                self.hub.remote_text_received(text.clone());
                match arboard::Clipboard::new().and_then(|mut cb| cb.set_text(text)) {
                    Ok(()) => {}
                    Err(e) => tracing::warn!("failed to write local clipboard: {e}"),
                }
            }
            Err(e) => tracing::debug!("failed to decode remote clipboard text: {e}"),
        }
    }

    fn on_file_contents_request(&mut self, _request: FileContentsRequest) {
        // 不支持文件传输，不响应（能力协商里也没声明）。
    }

    fn on_file_contents_response(&mut self, _response: FileContentsResponse<'_>) {}

    fn on_lock(&mut self, _data_id: LockDataId) {}

    fn on_unlock(&mut self, _data_id: LockDataId) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_text_format_prefers_unicode() {
        let formats = vec![
            ClipboardFormat::new(ClipboardFormatId::CF_TEXT),
            ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT),
        ];
        assert_eq!(
            pick_text_format(&formats),
            Some(ClipboardFormatId::CF_UNICODETEXT)
        );
    }

    #[test]
    fn pick_text_format_falls_back_to_ansi() {
        let formats = vec![ClipboardFormat::new(ClipboardFormatId::CF_TEXT)];
        assert_eq!(pick_text_format(&formats), Some(ClipboardFormatId::CF_TEXT));
    }

    #[test]
    fn pick_text_format_none_without_text() {
        let formats = vec![ClipboardFormat::new(ClipboardFormatId::CF_BITMAP)];
        assert_eq!(pick_text_format(&formats), None);
        assert_eq!(pick_text_format(&[]), None);
    }

    #[test]
    fn background_remote_copy_is_pending_until_active() {
        let hub = ClipboardHub::new();
        hub.set_active(Some(1));
        // 后台标签 2 远程复制：不立刻取，记待取。
        assert!(!hub.remote_copied(2, ClipboardFormatId::CF_UNICODETEXT));
        assert!(hub.lock().pending_remote.contains_key(&2));
        // 当前标签 1 远程复制：立刻取。
        assert!(hub.remote_copied(1, ClipboardFormatId::CF_UNICODETEXT));
    }

    #[test]
    fn remote_text_received_suppresses_echo() {
        let hub = ClipboardHub::new();
        hub.remote_text_received("hello".to_owned());
        // 轮询读到同样的本地文本：记录一致，不算本地新复制。
        hub.local_text_changed(Some("hello".to_owned()));
        assert_eq!(hub.local_text().as_deref(), Some("hello"));
    }

    #[test]
    fn first_local_read_is_baseline_only() {
        let hub = ClipboardHub::new();
        hub.local_text_changed(Some("old".to_owned()));
        assert_eq!(hub.local_text().as_deref(), Some("old"));
        hub.local_text_changed(Some("new".to_owned()));
        assert_eq!(hub.local_text().as_deref(), Some("new"));
        hub.local_text_changed(None);
        assert_eq!(hub.local_text(), None);
    }
}
