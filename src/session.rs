//! 每个标签一个独立会话：一个 IronRDP `RdpClient` 任务 + 一个输出事件
//! 消费任务。后台标签保持连接，只保留最新一帧（输出通道本身对 Image
//! 是 latest-only 策略），UI 只渲染当前标签。

use std::sync::{Arc, Mutex};

use ironrdp::client::config::{ClipboardType, ConfigBuilder, Destination};
use ironrdp::client::output_channel::output_channel;
use ironrdp::client::rdp::{RdpClient, RdpInputEvent, RdpInputSender, RdpOutputEvent};
use ironrdp::input::{Database, Operation};
use ironrdp::pdu::rdp::capability_sets::MajorPlatformType;

/// IronRDP 必填的客户端标识：平台类型按编译目标选。
fn platform_type() -> MajorPlatformType {
    #[cfg(windows)]
    {
        MajorPlatformType::WINDOWS
    }
    #[cfg(target_os = "macos")]
    {
        MajorPlatformType::OSX
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        MajorPlatformType::UNIX
    }
}

/// 客户端名：优先本机主机名（协议里当 hostname 用），取不到用 TabDesk。
fn client_name() -> String {
    for key in ["COMPUTERNAME", "HOSTNAME"] {
        if let Ok(name) = std::env::var(key) {
            if !name.trim().is_empty() {
                return name;
            }
        }
    }
    if let Ok(hostname) = std::fs::read_to_string("/etc/hostname") {
        let name = hostname.trim();
        if !name.is_empty() {
            return name.to_owned();
        }
    }
    "TabDesk".to_owned()
}

use crate::keymap;
use crate::profile::{ConnectionProfile, device_scale_factor};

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

    /// 连接中/已连接之外都算已结束，可以重连。
    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::Disconnected(_) | Self::Failed(_))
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
    pub profile: ConnectionProfile,
    pub title: String,
    input: RdpInputSender,
    input_db: Database,
    pub shared: Arc<Mutex<SharedState>>,
    /// 会话线程句柄；断开/重连/关闭时交给回收线程 join，
    /// 不在 UI 线程上等，避免界面卡住。
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Session {
    /// 启动会话：构建 IronRDP 配置并在 tokio 运行时里 spawn 客户端任务
    /// 与输出消费任务。`wake` 在状态/画面变化时被调用（唤醒 UI 重绘）。
    pub fn spawn(
        id: u64,
        profile: &ConnectionProfile,
        password: &str,
        desktop_size: (u16, u16),
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> anyhow::Result<Self> {
        let mut builder = ConfigBuilder::new()
            .with_destination(Destination::from_parts(profile.host.clone(), profile.port))
            .with_username(profile.username.clone())
            .with_password(password.to_owned())
            .with_desktop_width(desktop_size.0.max(320))
            .with_desktop_height(desktop_size.1.max(240))
            // 显示缩放：desktop scale factor 用用户选的百分比，
            // device scale factor 只允许 100/140/180，按档映射。
            .with_desktop_scale_factor(profile.scale_percent.clamp(100, 500))
            .with_device_scale_factor(device_scale_factor(profile.scale_percent))
            // IronRDP 必填的客户端标识，缺了 build() 直接报错。
            .with_client_build(1)
            .with_client_dir(
                std::env::current_exe()
                    .ok()
                    .and_then(|exe| exe.parent().map(|dir| dir.to_string_lossy().into_owned()))
                    .unwrap_or_else(|| "/".to_owned()),
            )
            .with_platform(platform_type())
            .with_client_name(client_name())
            // 原生剪贴板后端：文本+文件复制粘贴（FileGroupDescriptor/
            // FileContents），与 ironrdp-viewer 一致。多标签时每个会话
            // 各自监听系统剪贴板，本地复制会广播到所有标签。
            .with_clipboard(ClipboardType::Enable)
            // 与常规 RDP 客户端一致的通道开关（多为上游默认值，
            // 显式写明防上游改默认）：声音开、设备重定向开
            // （打印机/串并口/智能卡），驱动器不共享（默认无选中，
            // 不擅自共享本地磁盘）。
            .with_sound(true)
            .with_rdpdr(true)
            .with_printers(true)
            .with_ports(true)
            .with_smartcard(true)
            .with_server_pointer(true);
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
        let thread = std::thread::Builder::new()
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
                                // 指针形状/位置、RAIL 等事件暂不处理。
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
            profile: profile.clone(),
            title: profile.title().to_owned(),
            input,
            input_db: Database::new(),
            shared,
            thread: Some(thread),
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
    /// 本地输入状态以 Database 为准，接受极端拥塞下个别事件丢失。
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

    /// 主动断开：标签保留，状态变已断开，可重连。
    /// 旧会话线程交给回收线程 join，不泄漏也不卡 UI。
    pub fn disconnect(&mut self) {
        self.release_all();
        let _ = self.input.try_send(RdpInputEvent::Close);
        self.reap_thread();
        let mut state = self.shared.lock().expect("shared state poisoned");
        if !state.status.is_terminal() {
            state.status = SessionStatus::Disconnected("用户断开".to_owned());
        }
    }

    /// 关闭标签时用。
    pub fn close(&mut self) {
        self.disconnect();
    }

    fn reap_thread(&mut self) {
        if let Some(thread) = self.thread.take() {
            // detach 一个回收线程等它退出；会话线程收到 Close 后
            // 会结束连接循环并退出，这里只是确保它被 join。
            let _ = std::thread::Builder::new()
                .name(format!("tabdesk-reap-{}", self.id))
                .spawn(move || {
                    let _ = thread.join();
                });
        }
    }
}
