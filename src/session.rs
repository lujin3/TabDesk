//! 每个标签一个独立会话：一个 IronRDP `RdpClient` 任务 + 一个输出事件
//! 消费任务。后台标签保持连接，只保留最新一帧（输出通道本身对 Image
//! 是 latest-only 策略），UI 只渲染当前标签。

use std::sync::{Arc, Mutex};

use ironrdp::client::config::{ConfigBuilder, Destination};
use ironrdp::client::output_channel::output_channel;
use ironrdp::client::rdp::{RdpClient, RdpInputEvent, RdpInputSender, RdpOutputEvent};
use ironrdp::input::{Database, Operation};

use crate::keymap;
use crate::profile::ConnectionProfile;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionStatus {
    Connecting,
    Connected,
    Disconnected(String),
    Failed(String),
}

impl SessionStatus {
    pub fn label(&self) -> String {
        match self {
            Self::Connecting => "连接中…".to_owned(),
            Self::Connected => "已连接".to_owned(),
            Self::Disconnected(reason) => format!("已断开：{reason}"),
            Self::Failed(reason) => format!("连接失败：{reason}"),
        }
    }

    pub fn is_connected(&self) -> bool {
        matches!(self, Self::Connected)
    }
}

#[derive(Debug, Clone)]
pub struct Frame {
    /// 0x00RRGGBB 像素（与 ironrdp-viewer 交给 softbuffer 的格式一致）。
    pub buffer: Vec<u32>,
    pub width: u16,
    pub height: u16,
}

#[derive(Debug)]
pub struct SharedState {
    pub status: SessionStatus,
    pub frame: Option<Frame>,
    /// 每收到一帧自增，UI 用它判断纹理是否需要更新。
    pub frame_version: u64,
    pub desktop_size: Option<(u16, u16)>,
}

impl Default for SharedState {
    fn default() -> Self {
        Self {
            status: SessionStatus::Connecting,
            frame: None,
            frame_version: 0,
            desktop_size: None,
        }
    }
}

pub struct Session {
    pub id: u64,
    pub profile_id: String,
    pub title: String,
    input: RdpInputSender,
    input_db: Database,
    pub shared: Arc<Mutex<SharedState>>,
}

impl Session {
    /// 启动会话：构建 IronRDP 配置并在 tokio 运行时里 spawn 客户端任务
    /// 与输出消费任务。`wake` 在状态/画面变化时被调用（唤醒 UI 重绘）。
    pub fn spawn(
        id: u64,
        profile: &ConnectionProfile,
        password: &str,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> anyhow::Result<Self> {
        let mut builder = ConfigBuilder::new()
            .with_destination(Destination::from_parts(profile.host.clone(), profile.port))
            .with_username(profile.username.clone())
            .with_password(password.to_owned())
            .with_desktop_width(profile.desktop_width)
            .with_desktop_height(profile.desktop_height);
        if !profile.domain.trim().is_empty() {
            builder = builder.with_domain(profile.domain.clone());
        }
        let config = builder.build()?;

        let (output_sender, mut output_receiver) = output_channel(64);
        let client = RdpClient::new(config, output_sender);
        let input = client.input_sender();

        let shared = Arc::new(Mutex::new(SharedState::default()));
        let shared_for_task = Arc::clone(&shared);

        // RdpClient::run() 的 future 不是 Send（与 ironrdp-viewer 一致）：
        // 每个会话一条专用线程 + 自己的 tokio 运行时，输出消费任务
        // spawn 在同一运行时上，客户端结束后等它把最后的事件送完。
        std::thread::Builder::new()
            .name(format!("tabdesk-session-{id}"))
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_multi_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(e) => {
                        tracing::error!("failed to build session runtime: {e}");
                        return;
                    }
                };
                let output_task = runtime.spawn(async move {
                    while let Some(event) = output_receiver.recv().await {
                        let relevant = {
                            let mut state = shared_for_task.lock().expect("shared state poisoned");
                            match event {
                                RdpOutputEvent::Connected | RdpOutputEvent::AutoReconnected => {
                                    state.status = SessionStatus::Connected;
                                    true
                                }
                                RdpOutputEvent::Image {
                                    buffer,
                                    width,
                                    height,
                                } => {
                                    state.desktop_size = Some((width.get(), height.get()));
                                    state.frame = Some(Frame {
                                        buffer,
                                        width: width.get(),
                                        height: height.get(),
                                    });
                                    state.frame_version = state.frame_version.wrapping_add(1);
                                    true
                                }
                                RdpOutputEvent::DesktopSize(size) => {
                                    state.desktop_size = Some((size.width, size.height));
                                    true
                                }
                                RdpOutputEvent::ConnectionFailure(error) => {
                                    state.status = SessionStatus::Failed(format!("{error}"));
                                    true
                                }
                                RdpOutputEvent::Terminated(result) => {
                                    state.status = match result {
                                        Ok(reason) => {
                                            SessionStatus::Disconnected(format!("{reason}"))
                                        }
                                        Err(error) => SessionStatus::Failed(format!("{error}")),
                                    };
                                    true
                                }
                                // 指针形状/位置、剪贴板、RAIL 等事件第一版不处理。
                                _ => false,
                            }
                        };
                        if relevant {
                            wake();
                        }
                    }
                });
                runtime.block_on(client.run());
                let _ = runtime.block_on(output_task);
            })
            .expect("spawn session thread");

        Ok(Self {
            id,
            profile_id: profile.id.clone(),
            title: profile.title().to_owned(),
            input,
            input_db: Database::new(),
            shared,
        })
    }

    pub fn status(&self) -> SessionStatus {
        self.shared
            .lock()
            .expect("shared state poisoned")
            .status
            .clone()
    }

    pub fn desktop_size(&self) -> Option<(u16, u16)> {
        self.shared
            .lock()
            .expect("shared state poisoned")
            .desktop_size
    }

    /// 发送一批输入操作（键盘/鼠标/滚轮）。队列满时丢弃并记日志，
    /// 本地输入状态以 Database 为准（与 viewer 的 reserve-first 不同，
    /// 第一版接受极端拥塞下个别事件丢失，后续再改 reserve 语义）。
    pub fn send_operations(&mut self, operations: impl IntoIterator<Item = Operation>) {
        let events = self.input_db.apply(operations);
        if !events.is_empty()
            && let Err(e) = self.input.try_send(RdpInputEvent::FastPath(events))
        {
            tracing::warn!("input queue unavailable, dropping event: {e}");
        }
    }

    /// 释放所有按下的键和鼠标按钮（切换标签/退出捕获/关闭时调用，
    /// 防止远程端卡键）。
    pub fn release_all(&mut self) {
        let events = self.input_db.release_all();
        if !events.is_empty() {
            let _ = self.input.try_send(RdpInputEvent::FastPath(events));
        }
    }

    pub fn send_ctrl_alt_del(&mut self) {
        self.send_operations([
            Operation::KeyPressed(keymap::CTRL_LEFT),
            Operation::KeyPressed(keymap::ALT_LEFT),
            Operation::KeyPressed(keymap::DELETE),
            Operation::KeyReleased(keymap::DELETE),
            Operation::KeyReleased(keymap::ALT_LEFT),
            Operation::KeyReleased(keymap::CTRL_LEFT),
        ]);
    }

    /// 通知远程桌面尺寸变化。服务端不支持动态改尺寸时，IronRDP 会
    /// 在下一次（重）连接时使用新尺寸。
    pub fn resize(&self, width: u16, height: u16, scale_factor_percent: u32) {
        let _ = self.input.try_send(RdpInputEvent::Resize {
            width: width.max(320),
            height: height.max(240),
            scale_factor: scale_factor_percent.clamp(100, 500),
            physical_size: None,
        });
    }

    pub fn close(&mut self) {
        self.release_all();
        let _ = self.input.try_send(RdpInputEvent::Close);
    }
}
