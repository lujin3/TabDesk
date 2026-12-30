// Windows release 版用 GUI 子系统，启动时不带控制台黑框；
// debug 版保留控制台，方便 cargo run 看日志。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! TabDesk 入口：Slint 窗口 + 界面胶水（Controller）。
//!
//! 输入分工：
//! - 未捕获时键盘/鼠标交给 Slint 界面（连接管理、表单、标签栏），
//!   只拦截本地快捷键：Ctrl+Alt+Enter / F11 切全屏、全屏时 Esc 退出；
//! - 点击远程画面进入捕获后，FocusScope 的 key-pressed/key-released
//!   与桌面 TouchArea 的鼠标/滚轮事件转成 RDP 输入发给当前标签，
//!   修饰键状态按事件里的 modifiers 同步（左右靠特殊键码区分）；
//! - Esc 退出捕获（不发远程），点击画面外（letterbox/顶栏）也退出，
//!   退出/切换标签时释放所有按键，防止远程端卡键；
//! - 捕获时 Ctrl+Alt+End 给远程端发 Ctrl+Alt+Del；
//! - 剪贴板用 IronRDP 原生后端（文本+文件），多标签各自监听系统剪贴板。
//!
//! 会话线程通过 wake 回调 invoke_from_event_loop 刷新界面；另有
//! 16ms 定时器兜底处理resize 防抖与自适应尺寸检查。

mod app;
mod keymap;
mod profile;
mod secret;
mod session;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use i_slint_backend_winit::WinitWindowAccessor;
use ironrdp::input::{MouseButton, MousePosition, Operation, WheelRotations};
use slint::{Color, ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};

use app::{App, ProfileForm};
use profile::{DisplayMode, SCALE_OPTIONS};
use session::SessionStatus;

slint::include_modules!();

/// macOS 保留原生装饰（红绿灯），其余平台顶栏即标题栏。
const CUSTOM_FRAME: bool = !cfg!(target_os = "macos");
const BAR_HEIGHT: f32 = 36.0;

struct Controller {
    app: App,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// 防抖中的远程桌面尺寸调整：(到期时间, 宽, 高)（物理像素）。
    pending_resize: Option<(Instant, u16, u16)>,
    last_sent_resize: Option<(u64, u16, u16)>,
    /// 上次同步给界面的状态签名，没变就不重建模型。
    signature: String,
    /// 已上传的画面帧 (tab id, frame version)。
    shown_frame: Option<(u64, u64)>,
    /// 画面实际绘制矩形（中央区逻辑坐标 x, y, w, h），鼠标换算用。
    image_rect: Option<(f32, f32, f32, f32)>,
    /// 中央区逻辑尺寸（窗口宽, 窗口高 - 顶栏）。
    central_size: (f32, f32),
    scale_factor: f32,
    /// 全屏时顶栏是否浮现（鼠标移到顶部边缘）。
    top_revealed: bool,
    /// 已同步过字段的表单/密码弹窗标识，防刷新覆盖正在输入的内容。
    synced_form: Option<Option<String>>,
    synced_password: Option<String>,
    /// 修饰键按下状态跟踪（成对转发，见 keymap::ModifierTracker）。
    modifiers: keymap::ModifierTracker,
    /// winit 原始事件跟踪的修饰键状态（本地快捷键判定用）。
    key_mods: (bool, bool, bool), // ctrl, alt, shift
    /// 连接页侧边栏过滤：0 全部连接 / 1 已打开。
    home_filter: i32,
    /// Windows DWM 窗口圆角是否已设置（窗口创建后设置一次）。
    corner_applied: bool,
}

impl Controller {
    fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            app: App::new(),
            wake,
            pending_resize: None,
            last_sent_resize: None,
            signature: String::new(),
            shown_frame: None,
            image_rect: None,
            central_size: (1280.0, 752.0),
            scale_factor: 1.0,
            top_revealed: false,
            synced_form: None,
            synced_password: None,
            modifiers: keymap::ModifierTracker::default(),
            key_mods: (false, false, false),
            home_filter: 0,
            corner_applied: false,
        }
    }

    fn exit_capture(&mut self) {
        if self.app.captured {
            self.app.end_capture();
            self.modifiers.clear();
            if let Some(session) = self.app.active_session() {
                session.release_all();
            }
        }
    }

    fn set_fullscreen(&mut self, ui: &AppWindow, target: bool) {
        ui.window().set_fullscreen(target);
        self.app.fullscreen = target;
        self.top_revealed = false;
        // 尺寸变化后远程分辨率防抖跟随（refresh 里也会自适应检查）。
        self.schedule_remote_resize();
        self.refresh(ui);
    }

    fn schedule_remote_resize(&mut self) {
        // 只有「适应窗口大小」模式随窗口改远程尺寸；
        // 自定义/屏幕分辨率（拉伸或固定）都不发 Resize。
        if let Some(session) = self.app.active_tab.and_then(|i| self.app.tabs.get(i))
            && !session.profile.display_mode.follows_window()
        {
            self.pending_resize = None;
            return;
        }
        let (w, h) = self.app.desktop_size_px;
        // 防抖：拖动窗口时不连续发 Resize，停下 300ms 后发一次。
        self.pending_resize = Some((Instant::now() + Duration::from_millis(300), w, h));
    }

    /// 把中央区逻辑坐标换算成远程桌面坐标（按画面绘制矩形缩放）。
    fn to_remote_position(&self, x: f32, y: f32) -> Option<MousePosition> {
        let (rx, ry, rw, rh) = self.image_rect?;
        let session = self.app.tabs.get(self.app.active_tab?)?;
        let (desktop_w, desktop_h) = session.desktop_size()?;
        let rel_x = (x - rx) / rw.max(1.0);
        let rel_y = (y - ry) / rh.max(1.0);
        Some(MousePosition {
            x: (rel_x * desktop_w as f32).clamp(0.0, desktop_w.saturating_sub(1) as f32) as u16,
            y: (rel_y * desktop_h as f32).clamp(0.0, desktop_h.saturating_sub(1) as f32) as u16,
        })
    }

    fn point_in_image(&self, x: f32, y: f32) -> bool {
        self.image_rect
            .is_some_and(|(rx, ry, rw, rh)| x >= rx && x < rx + rw && y >= ry && y < ry + rh)
    }

    /// 同步界面状态：签名变了才重建 tab/卡片模型；画面帧按版本更新；
    /// 顺带做resize 防抖到期与自适应尺寸检查。
    fn refresh(&mut self, ui: &AppWindow) {
        // 钥匙串探测延后到窗口显示后的首次刷新，不拖冷启动。
        self.app.probe_remembered();
        // Windows 无边框窗口圆角：winit 窗口就绪后设置一次。
        if !self.corner_applied {
            self.corner_applied = apply_window_corner(ui);
        }
        // 窗口几何：中央区逻辑尺寸与物理像素桌面尺寸。
        let scale = ui.window().scale_factor().max(0.1);
        self.scale_factor = scale;
        let size = ui.window().size();
        let logical_w = size.width as f32 / scale;
        let logical_h = size.height as f32 / scale;
        self.app.fullscreen = ui.window().is_fullscreen();
        let bar_h = if self.app.fullscreen { 0.0 } else { BAR_HEIGHT };
        self.central_size = (logical_w, (logical_h - bar_h).max(1.0));
        let desktop_px = (
            (self.central_size.0 * scale).round().clamp(320.0, 65535.0) as u16,
            (self.central_size.1 * scale).round().clamp(240.0, 65535.0) as u16,
        );
        if desktop_px != self.app.desktop_size_px {
            self.app.desktop_size_px = desktop_px;
            self.schedule_remote_resize();
        }
        // 本机屏幕分辨率（窗口所在显示器）；拿不到时保持上次的值，
        // 「屏幕分辨率」模式退回近似尺寸。
        if let Some(Some(monitor_size)) = ui
            .window()
            .with_winit_window(|window| window.current_monitor().map(|m| m.size()))
        {
            self.app.screen_size_px = (
                monitor_size.width.clamp(320, 65535) as u16,
                monitor_size.height.clamp(240, 65535) as u16,
            );
        }

        let now = Instant::now();

        // 自适应：连接刚建立/切换标签后远程尺寸与画面区不一致时
        // 主动排 resize；last_sent_resize 防服务端不支持时反复发。
        if self.pending_resize.is_none() && !self.app.show_home {
            let target = self.app.desktop_size_px;
            if let Some(session) = self.app.active_session()
                && session.status().is_connected()
                && let Some(current) = session.desktop_size()
                && current != target
                && self.last_sent_resize != Some((session.id, target.0, target.1))
            {
                self.schedule_remote_resize();
            }
        }
        if let Some((deadline, width, height)) = self.pending_resize
            && now >= deadline
        {
            self.pending_resize = None;
            if let Some(session) = self.app.active_session() {
                let key = (session.id, width, height);
                if self.last_sent_resize != Some(key) {
                    session.resize(width, height, (scale * 100.0).round() as u32);
                    self.last_sent_resize = Some(key);
                }
            }
        }

        self.sync_frame(ui);
        self.sync_dialogs(ui);

        let signature = self.state_signature(ui);
        if signature != self.signature {
            self.signature = signature;
            self.sync_models(ui);
        }
        ui.set_top_revealed(self.top_revealed);
    }

    fn state_signature(&self, ui: &AppWindow) -> String {
        let mut sig = format!(
            "home={} filter={} active={:?} fs={} max={} msg={:?} secret={:?} form={} pw={}",
            self.app.show_home,
            self.home_filter,
            self.app.active_tab,
            self.app.fullscreen,
            ui.window().is_maximized(),
            self.app.message,
            self.app.secret_unavailable,
            self.app.form.is_some(),
            self.app.password_prompt.is_some(),
        );
        for tab in &self.app.tabs {
            sig.push_str(&format!("|tab:{}:{:?}", tab.title, tab.status()));
        }
        for profile in &self.app.store.profiles {
            sig.push_str(&format!(
                "|card:{}:{}:{}:{}:{}:{}:{}",
                profile.id,
                profile.title(),
                profile.host,
                profile.port,
                profile.username,
                profile.domain,
                self.app.remembered.contains(&profile.id),
            ));
        }
        sig
    }

    fn sync_models(&mut self, ui: &AppWindow) {
        let tabs: Vec<TabItem> = self
            .app
            .tabs
            .iter()
            .map(|tab| TabItem {
                title: tab.title.clone().into(),
                status: match tab.status() {
                    SessionStatus::Connecting => 0,
                    SessionStatus::Connected => 1,
                    SessionStatus::Disconnected(_) | SessionStatus::Failed(_) => 2,
                },
            })
            .collect();
        ui.set_tabs(ModelRc::new(VecModel::from(tabs)));
        ui.set_active_tab(self.app.active_tab.map_or(-1, |i| i as i32));
        ui.set_show_home(self.app.show_home);
        ui.set_home_filter(self.home_filter);
        ui.set_fullscreen(self.app.fullscreen);
        ui.set_win_maximized(ui.window().is_maximized());
        ui.set_message(self.app.message.clone().unwrap_or_default().into());
        ui.set_secret_hint(
            self.app
                .secret_unavailable
                .clone()
                .unwrap_or_default()
                .into(),
        );
        ui.set_form_open(self.app.form.is_some());
        ui.set_password_open(self.app.password_prompt.is_some());

        // 断开/连接中遮罩
        let (overlay_visible, overlay_text, can_reconnect) =
            match self.app.active_tab.and_then(|i| self.app.tabs.get(i)) {
                Some(session) if !self.app.show_home && !session.status().is_connected() => {
                    let status = session.status();
                    (true, status.label(), status.is_terminal())
                }
                _ => (false, String::new(), false),
            };
        ui.set_desktop_stretch(
            self.app
                .active_tab
                .and_then(|i| self.app.tabs.get(i))
                .is_some_and(|session| session.profile.display_mode.fills_central()),
        );
        ui.set_overlay_visible(overlay_visible);
        ui.set_overlay_text(overlay_text.into());
        ui.set_can_reconnect(can_reconnect);

        let cards: Vec<CardItem> = self
            .app
            .store
            .profiles
            .iter()
            .enumerate()
            .filter(|(_, profile)| {
                // 侧边栏「已打开」只显示已开标签的连接。
                self.home_filter != 1 || self.app.tabs.iter().any(|t| t.profile.id == profile.id)
            })
            .map(|(profile_index, profile)| {
                let remembered = self.app.remembered.contains(&profile.id);
                let account = if profile.domain.trim().is_empty() {
                    profile.username.clone()
                } else {
                    format!("{}\\{}", profile.domain, profile.username)
                };
                let meta = if remembered && !account.is_empty() {
                    format!("{account} · 已记住密码")
                } else if remembered {
                    "已记住密码".to_owned()
                } else {
                    account
                };
                let (from, to) = avatar_colors(&profile.id);
                CardItem {
                    profile_index: profile_index as i32,
                    title: profile.title().to_owned().into(),
                    initial: profile
                        .title()
                        .chars()
                        .next()
                        .map(|c| c.to_string())
                        .unwrap_or_else(|| "?".to_owned())
                        .into(),
                    host_line: format!("{}:{}", profile.host, profile.port).into(),
                    meta_line: meta.into(),
                    remembered,
                    is_open: self.app.tabs.iter().any(|t| t.profile.id == profile.id),
                    avatar_from: from,
                    avatar_to: to,
                }
            })
            .collect();
        ui.set_cards(ModelRc::new(VecModel::from(cards)));
    }

    /// 当前标签的最新帧 -> Slint Image；同时算画面绘制矩形。
    fn sync_frame(&mut self, ui: &AppWindow) {
        let Some(session) = self.app.active_tab.and_then(|i| self.app.tabs.get(i)) else {
            self.image_rect = None;
            return;
        };
        let (frame, version, desktop_size) = {
            let state = session.shared.lock().expect("shared state poisoned");
            (state.frame.clone(), state.frame_version, state.desktop_size)
        };
        // 绘制矩形按桌面尺寸等比居中（与 .slint 里 Image 的算法一致）。
        if let Some((dw, dh)) = desktop_size {
            let (cw, ch) = self.central_size;
            if session.profile.display_mode.fills_central() {
                // 拉伸：画面填满中央区，鼠标按拉伸后矩形映射。
                self.image_rect = Some((0.0, 0.0, cw, ch));
            } else {
                let scale = (cw / dw as f32).min(ch / dh as f32);
                let (w, h) = (dw as f32 * scale, dh as f32 * scale);
                self.image_rect = Some(((cw - w) / 2.0, (ch - h) / 2.0, w, h));
            }
        } else {
            self.image_rect = None;
        }
        if self.shown_frame == Some((session.id, version)) {
            return;
        }
        let Some(frame) = frame else {
            return;
        };
        self.shown_frame = Some((session.id, version));
        let mut buffer =
            SharedPixelBuffer::<Rgba8Pixel>::new(frame.width as u32, frame.height as u32);
        for (dst, src) in buffer
            .make_mut_bytes()
            .chunks_exact_mut(4)
            .zip(&frame.buffer)
        {
            // 帧像素是 0x00RRGGBB。
            dst[0] = (src >> 16) as u8;
            dst[1] = (src >> 8) as u8;
            dst[2] = *src as u8;
            dst[3] = 255;
        }
        ui.set_desktop_w(frame.width as i32);
        ui.set_desktop_h(frame.height as i32);
        ui.set_desktop_image(Image::from_rgba8(buffer));
    }

    /// 表单/密码弹窗打开时把字段填进界面（只填一次，不覆盖输入）。
    fn sync_dialogs(&mut self, ui: &AppWindow) {
        match &self.app.form {
            Some(form) => {
                if self.synced_form.as_ref() != Some(&form.editing_id) {
                    self.synced_form = Some(form.editing_id.clone());
                    ui.set_form_title(
                        if form.editing_id.is_some() {
                            "编辑连接"
                        } else {
                            "新增连接"
                        }
                        .into(),
                    );
                    ui.set_form_name(form.name.clone().into());
                    ui.set_form_host(form.host.clone().into());
                    ui.set_form_port(form.port.clone().into());
                    ui.set_form_username(form.username.clone().into());
                    ui.set_form_domain(form.domain.clone().into());
                    ui.set_form_remember(form.remember);
                    ui.set_form_display_mode(form.display_mode.index() as i32);
                    ui.set_form_custom_width(form.custom_width.clone().into());
                    ui.set_form_custom_height(form.custom_height.clone().into());
                    ui.set_form_scale_index(
                        SCALE_OPTIONS
                            .iter()
                            .position(|v| *v == form.scale_percent)
                            .unwrap_or(0) as i32,
                    );
                    ui.set_form_error("".into());
                }
                let remembered = form
                    .editing_id
                    .as_ref()
                    .is_some_and(|id| self.app.remembered.contains(id));
                ui.set_form_remembered(remembered);
            }
            None => self.synced_form = None,
        }
        match &self.app.password_prompt {
            Some(prompt) => {
                if self.synced_password.as_deref() != Some(prompt.profile_id.as_str()) {
                    self.synced_password = Some(prompt.profile_id.clone());
                    let profile = self
                        .app
                        .store
                        .profiles
                        .iter()
                        .find(|p| p.id == prompt.profile_id)
                        .cloned()
                        .or_else(|| {
                            prompt
                                .reconnect_tab
                                .and_then(|idx| self.app.tabs.get(idx))
                                .map(|s| s.profile.clone())
                        });
                    if let Some(profile) = profile {
                        let account = if profile.domain.trim().is_empty() {
                            profile.username.clone()
                        } else {
                            format!("{}\\{}", profile.domain, profile.username)
                        };
                        ui.set_password_title(
                            format!(
                                "{} {}",
                                if prompt.reconnect_tab.is_some() {
                                    "重连"
                                } else {
                                    "连接"
                                },
                                profile.title()
                            )
                            .into(),
                        );
                        ui.set_password_subtitle(
                            format!("{}:{} · {}", profile.host, profile.port, account).into(),
                        );
                    }
                    ui.set_password_text("".into());
                    ui.set_password_remember(prompt.remember);
                }
            }
            None => self.synced_password = None,
        }
    }

    /// winit 原始键盘事件（Slint 之前拦截，与 ironrdp-viewer 同路：
    /// PhysicalKey 直接映射 scancode 转发）。返回 true 表示已消费、
    /// 不再给 Slint。捕获时全部转发（本地快捷键除外）；未捕获时
    /// 只拦本地快捷键，其余放行给 Slint 表单等。
    fn handle_winit_key(
        &mut self,
        ui: &AppWindow,
        code: winit::keyboard::KeyCode,
        pressed: bool,
    ) -> bool {
        use winit::keyboard::KeyCode::*;
        match code {
            ControlLeft | ControlRight => self.key_mods.0 = pressed,
            AltLeft | AltRight => self.key_mods.1 = pressed,
            ShiftLeft | ShiftRight => self.key_mods.2 = pressed,
            _ => {}
        }
        let (ctrl, alt, shift) = self.key_mods;
        let dialog_open = self.app.form.is_some() || self.app.password_prompt.is_some();

        // 本地快捷键（与 classify_key 同规则）。
        if pressed && ctrl && alt && code == Enter {
            let target = !self.app.fullscreen;
            self.set_fullscreen(ui, target);
            return true;
        }
        if self.app.captured {
            if pressed && ctrl && alt && code == End {
                if let Some(session) = self.app.active_session() {
                    session.send_ctrl_alt_del();
                }
                return true;
            }
            if pressed && code == Escape && !ctrl && !alt && !shift {
                self.exit_capture();
                self.refresh(ui);
                return true;
            }
            // 捕获：物理键直达远程，Alt+Tab/Win 键等系统组合也一样。
            if let Some(scancode) = keymap::map_key_code(code)
                && let Some(session) = self.app.active_session()
            {
                session.send_operations([if pressed {
                    Operation::KeyPressed(scancode)
                } else {
                    Operation::KeyReleased(scancode)
                }]);
            }
            return true;
        }
        if pressed && code == F11 && !dialog_open {
            let target = !self.app.fullscreen;
            self.set_fullscreen(ui, target);
            return true;
        }
        if pressed && code == Escape && !ctrl && !alt && !shift {
            if dialog_open {
                self.app.form = None;
                self.app.password_prompt = None;
                self.app.password_input.clear();
                self.refresh(ui);
                return true;
            }
            if self.app.fullscreen {
                self.set_fullscreen(ui, false);
                return true;
            }
        }
        false
    }

    /// 键盘事件（pressed=true/false）。返回 true 表示已消费。
    /// 去向判定在 keymap::classify_key（有单测覆盖组合键）。
    fn handle_key(
        &mut self,
        ui: &AppWindow,
        event: &slint::language::KeyEvent,
        pressed: bool,
    ) -> bool {
        let text = event.text.as_str();
        let mods = &event.modifiers;
        let action = keymap::classify_key(
            self.app.captured,
            self.app.fullscreen,
            self.app.form.is_some() || self.app.password_prompt.is_some(),
            pressed,
            text,
            mods.control,
            mods.alt,
            mods.shift,
        );
        match action {
            keymap::KeyAction::ToggleFullscreen => {
                let target = !self.app.fullscreen;
                self.set_fullscreen(ui, target);
                true
            }
            keymap::KeyAction::ExitFullscreen => {
                self.set_fullscreen(ui, false);
                true
            }
            keymap::KeyAction::CloseDialog => {
                self.app.form = None;
                self.app.password_prompt = None;
                self.app.password_input.clear();
                self.refresh(ui);
                true
            }
            keymap::KeyAction::ExitCapture => {
                self.exit_capture();
                self.refresh(ui);
                true
            }
            keymap::KeyAction::SendCtrlAltDel => {
                if let Some(session) = self.app.active_session() {
                    session.send_ctrl_alt_del();
                }
                true
            }
            keymap::KeyAction::Local => false,
            keymap::KeyAction::Forward => {
                let mut ops: Vec<Operation> = Vec::new();
                if keymap::is_modifier(text) {
                    if let Some((scancode, down)) = self.modifiers.on_modifier(text, pressed) {
                        ops.push(if down {
                            Operation::KeyPressed(scancode)
                        } else {
                            Operation::KeyReleased(scancode)
                        });
                    }
                } else {
                    if pressed {
                        // 补发缺失的修饰键按下，保证组合键成对到达。
                        for (scancode, _) in self.modifiers.ensure_pressed(
                            mods.shift,
                            mods.control,
                            mods.alt,
                            mods.meta,
                        ) {
                            ops.push(Operation::KeyPressed(scancode));
                        }
                    }
                    if let Some(scancode) = keymap::map_key_text(text) {
                        ops.push(if pressed {
                            Operation::KeyPressed(scancode)
                        } else {
                            Operation::KeyReleased(scancode)
                        });
                    }
                    if !pressed {
                        for (scancode, _) in self.modifiers.release_synthetic(
                            mods.shift,
                            mods.control,
                            mods.alt,
                            mods.meta,
                        ) {
                            ops.push(Operation::KeyReleased(scancode));
                        }
                    }
                }
                if !ops.is_empty()
                    && let Some(session) = self.app.active_session()
                {
                    session.send_operations(ops);
                }
                true
            }
        }
    }

    /// 桌面区鼠标按键。kind: 0 down / 1 up / 2 cancel，
    /// button: 0 left / 1 right / 2 middle / 3 back / 4 forward。
    fn handle_desktop_pointer(&mut self, ui: &AppWindow, kind: i32, button: i32, x: f32, y: f32) {
        if self.app.show_home {
            return;
        }
        if !self.app.captured {
            // 点击画面进入捕获，并把这次点击也发过去。
            if kind == 0 && button == 0 && self.point_in_image(x, y) {
                self.app.begin_capture();
            } else {
                return;
            }
        } else if kind == 0 && !self.point_in_image(x, y) {
            // 点击画面外（letterbox）：退出捕获。
            self.exit_capture();
            self.refresh(ui);
            return;
        }
        let mouse_button = match button {
            0 => MouseButton::Left,
            1 => MouseButton::Right,
            2 => MouseButton::Middle,
            3 => MouseButton::X1,
            4 => MouseButton::X2,
            _ => return,
        };
        let position = self.to_remote_position(x, y);
        if let Some(session) = self.app.active_session() {
            let mut ops = Vec::with_capacity(2);
            if let Some(position) = position {
                ops.push(Operation::MouseMove(position));
            }
            ops.push(if kind == 0 {
                Operation::MouseButtonPressed(mouse_button)
            } else {
                Operation::MouseButtonReleased(mouse_button)
            });
            session.send_operations(ops);
        }
    }

    fn handle_desktop_moved(&mut self, ui: &AppWindow, x: f32, y: f32) {
        // 全屏顶栏浮现：鼠标到顶部边缘（中央区坐标即窗口坐标）。
        if self.app.fullscreen {
            let revealed = y < 56.0;
            if revealed != self.top_revealed {
                self.top_revealed = revealed;
                ui.set_top_revealed(revealed);
            }
        }
        if self.app.captured
            && let Some(position) = self.to_remote_position(x, y)
            && let Some(session) = self.app.active_session()
        {
            session.send_operations([Operation::MouseMove(position)]);
        }
    }

    fn handle_desktop_scroll(&mut self, delta_x: f32, delta_y: f32) -> bool {
        if !self.app.captured {
            return false;
        }
        // Slint 滚轮增量是逻辑像素（向上/左为正？与 winit LineDelta
        // 同向：delta-y 正值表示内容向下滚的反方向）。RDP 轮单位
        // 120 一格；像素增量按 1:1 转发，触控板细滚也跟手。
        let ops: Vec<Operation> = [(delta_x, false), (delta_y, true)]
            .into_iter()
            .filter(|(units, _)| units.abs() > 0.01)
            .map(|(units, is_vertical)| {
                Operation::WheelRotations(WheelRotations {
                    is_vertical,
                    rotation_units: units.clamp(-32768.0, 32767.0) as i16,
                })
            })
            .collect();
        if !ops.is_empty()
            && let Some(session) = self.app.active_session()
        {
            session.send_operations(ops);
        }
        true
    }
}

/// 头像渐变色：按连接 id 哈希选一组。
fn avatar_colors(id: &str) -> (Color, Color) {
    const PAIRS: [(u8, u8, u8, u8, u8, u8); 6] = [
        (0x00, 0x71, 0xe3, 0xaf, 0x52, 0xde),
        (0x34, 0xc7, 0x59, 0x30, 0xb0, 0xc7),
        (0xff, 0x95, 0x00, 0xff, 0x5f, 0x57),
        (0x30, 0xb0, 0xc7, 0x00, 0x71, 0xe3),
        (0xff, 0x2d, 0x55, 0xaf, 0x52, 0xde),
        (0x28, 0xc8, 0x40, 0x34, 0xc7, 0x59),
    ];
    let hash = id
        .bytes()
        .fold(0usize, |acc, b| acc.wrapping_add(b as usize));
    let (r1, g1, b1, r2, g2, b2) = PAIRS[hash % PAIRS.len()];
    (
        Color::from_rgb_u8(r1, g1, b1),
        Color::from_rgb_u8(r2, g2, b2),
    )
}

/// winit 事件拦截器：在 Slint 之前拿到原始键盘事件。
struct KeyInterceptor {
    controller: Rc<RefCell<Controller>>,
    ui: Rc<RefCell<Option<slint::Weak<AppWindow>>>>,
}

impl i_slint_backend_winit::CustomApplicationHandler for KeyInterceptor {
    fn window_event(
        &mut self,
        _event_loop: &winit::event_loop::ActiveEventLoop,
        _window_id: winit::window::WindowId,
        _winit_window: Option<&winit::window::Window>,
        _slint_window: Option<&slint::Window>,
        event: &winit::event::WindowEvent,
    ) -> i_slint_backend_winit::EventResult {
        if let winit::event::WindowEvent::KeyboardInput { event, .. } = event
            && let winit::keyboard::PhysicalKey::Code(code) = event.physical_key
            && let Some(ui) = self.ui.borrow().as_ref().and_then(|weak| weak.upgrade())
            && self.controller.borrow_mut().handle_winit_key(
                &ui,
                code,
                event.state == winit::event::ElementState::Pressed,
            )
        {
            return i_slint_backend_winit::EventResult::PreventDefault;
        }
        i_slint_backend_winit::EventResult::Propagate
    }
}

/// Windows：用 DWM 给无边框窗口加圆角（Win11 DWMWCP_ROUND）。
/// 返回是否已成功设置（窗口未就绪时返回 false，refresh 里重试）。
#[cfg(windows)]
fn apply_window_corner(ui: &AppWindow) -> bool {
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
    };
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    ui.window()
        .with_winit_window(|window| {
            let Ok(handle) = window.window_handle() else {
                return false;
            };
            let RawWindowHandle::Win32(win32) = handle.as_raw() else {
                return false;
            };
            let preference = DWMWCP_ROUND;
            // SAFETY: hwnd 来自当前窗口的 raw-window-handle，调用期间有效；
            // pvattribute 指向栈上 i32，cbattribute 为其字节数。
            let hr = unsafe {
                DwmSetWindowAttribute(
                    win32.hwnd.get() as _,
                    DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                    &preference as *const _ as *const core::ffi::c_void,
                    core::mem::size_of_val(&preference) as u32,
                )
            };
            hr >= 0
        })
        .unwrap_or(false)
}

/// 非 Windows：macOS 原生装饰自带圆角，Linux 不处理。
#[cfg(not(windows))]
fn apply_window_corner(_ui: &AppWindow) -> bool {
    true
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "tabdesk=info".into()),
        )
        .init();

    // 先建 Controller 并注册 winit 事件拦截后端，再建窗口。
    let ui_slot: Rc<RefCell<Option<slint::Weak<AppWindow>>>> = Rc::new(RefCell::new(None));
    let wake_slot: Arc<std::sync::Mutex<Option<slint::Weak<AppWindow>>>> =
        Arc::new(std::sync::Mutex::new(None));
    let wake: Arc<dyn Fn() + Send + Sync> = {
        let wake_slot = Arc::clone(&wake_slot);
        Arc::new(move || {
            let weak = wake_slot.lock().expect("wake slot poisoned").clone();
            // 唤醒事件循环即可：16ms 定时器负责真正刷新。
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(weak) = weak {
                    let _ = weak.upgrade();
                }
            });
        })
    };
    let controller = Rc::new(RefCell::new(Controller::new(Arc::clone(&wake))));
    let backend = i_slint_backend_winit::Backend::builder()
        .with_custom_application_handler(Box::new(KeyInterceptor {
            controller: Rc::clone(&controller),
            ui: Rc::clone(&ui_slot),
        }))
        .build()?;
    slint::platform::set_platform(Box::new(backend))?;

    let ui = AppWindow::new()?;
    ui.set_custom_frame(CUSTOM_FRAME);
    *ui_slot.borrow_mut() = Some(ui.as_weak());
    *wake_slot.lock().expect("wake slot poisoned") = Some(ui.as_weak());

    // 定时器兜底：resize 防抖、状态签名检查。
    let timer = slint::Timer::default();
    {
        let controller = Rc::clone(&controller);
        let weak = ui.as_weak();
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(16),
            move || {
                if let Some(ui) = weak.upgrade() {
                    controller.borrow_mut().refresh(&ui);
                }
            },
        );
    }

    macro_rules! on {
        ($method:ident, |$c:ident, $ui:ident $(, $arg:ident)*| $body:block) => {{
            let controller = Rc::clone(&controller);
            let weak = ui.as_weak();
            ui.$method(move |$($arg),*| {
                let Some($ui) = weak.upgrade() else { return };
                #[allow(unused_mut)]
                let mut $c = controller.borrow_mut();
                $body
            });
        }};
    }

    on!(on_tab_selected, |c, ui, idx| {
        c.app.switch_tab(idx as usize);
        c.refresh(&ui);
    });
    on!(on_tab_closed, |c, ui, idx| {
        c.exit_capture();
        c.app.close_tab(idx as usize);
        c.refresh(&ui);
    });
    on!(on_home_closed, |c, ui| {
        if let Some(idx) = c.app.active_tab {
            c.app.switch_tab(idx);
        }
        c.refresh(&ui);
    });
    on!(on_new_connection, |c, ui| {
        c.exit_capture();
        c.app.show_home = true;
        c.refresh(&ui);
    });
    on!(on_card_clicked, |c, ui, idx| {
        let Some(profile) = c.app.store.profiles.get(idx as usize).cloned() else {
            return;
        };
        // 已打开的连接点卡片直接切换，不重复开标签。
        if let Some(tab_idx) = c.app.tabs.iter().position(|t| t.profile.id == profile.id) {
            c.app.switch_tab(tab_idx);
        } else {
            let wake = Arc::clone(&c.wake);
            c.app.request_connect(&profile.id, &wake);
        }
        c.refresh(&ui);
    });
    on!(on_card_edit, |c, ui, idx| {
        if let Some(profile) = c.app.store.profiles.get(idx as usize).cloned() {
            let mut form = ProfileForm::from_profile(&profile);
            form.remember =
                c.app.remembered.contains(&profile.id) || c.app.remember_pref.contains(&profile.id);
            c.app.form = Some(form);
            c.synced_form = None;
        }
        c.refresh(&ui);
    });
    on!(on_card_delete, |c, ui, idx| {
        if let Some(profile) = c.app.store.profiles.get(idx as usize).cloned() {
            c.app.delete_profile(&profile.id);
        }
        c.refresh(&ui);
    });
    on!(on_sidebar_selected, |c, ui, filter| {
        c.home_filter = filter;
        c.refresh(&ui);
    });
    on!(on_card_new, |c, ui| {
        c.app.form = Some(ProfileForm::default());
        c.synced_form = None;
        c.refresh(&ui);
    });
    on!(on_form_cancel, |c, ui| {
        c.app.form = None;
        c.refresh(&ui);
    });
    on!(on_form_clear_password, |c, ui| {
        if let Some(id) = c.app.form.as_ref().and_then(|f| f.editing_id.clone()) {
            c.app.forget_password(&id);
            ui.set_form_remember(false);
        }
        c.refresh(&ui);
    });
    on!(on_form_save, |c, ui| {
        let Some(mut form) = c.app.form.clone() else {
            return;
        };
        form.name = ui.get_form_name().to_string();
        form.host = ui.get_form_host().to_string();
        form.port = ui.get_form_port().to_string();
        form.username = ui.get_form_username().to_string();
        form.domain = ui.get_form_domain().to_string();
        form.remember = ui.get_form_remember();
        form.display_mode = DisplayMode::ALL
            .get(ui.get_form_display_mode() as usize)
            .copied()
            .unwrap_or_default();
        form.custom_width = ui.get_form_custom_width().to_string();
        form.custom_height = ui.get_form_custom_height().to_string();
        form.scale_percent = SCALE_OPTIONS
            .get(ui.get_form_scale_index() as usize)
            .copied()
            .unwrap_or(100);
        match form.to_profile() {
            Ok(profile) => {
                if let Some(existing) = c.app.store.profiles.iter_mut().find(|p| p.id == profile.id)
                {
                    *existing = profile.clone();
                } else {
                    c.app.store.profiles.push(profile.clone());
                }
                // 「记住密码」勾选语义：取消勾选且已记住 -> 清除；
                // 勾选但还没存密码 -> 下次输密码时预勾选。
                if !form.remember && c.app.remembered.contains(&profile.id) {
                    c.app.forget_password(&profile.id);
                } else if form.remember && !c.app.remembered.contains(&profile.id) {
                    c.app.remember_pref.insert(profile.id.clone());
                } else if !form.remember {
                    c.app.remember_pref.remove(&profile.id);
                }
                c.app.form = None;
                c.app.message = None;
                c.app.save_profiles();
            }
            Err(e) => {
                ui.set_form_error(e.into());
            }
        }
        c.refresh(&ui);
    });
    on!(on_password_cancel, |c, ui| {
        c.app.password_prompt = None;
        c.app.password_input.clear();
        c.refresh(&ui);
    });
    on!(on_password_connect, |c, ui| {
        c.app.password_input = ui.get_password_text().to_string();
        if let Some(prompt) = &mut c.app.password_prompt {
            prompt.remember = ui.get_password_remember();
        }
        let wake = Arc::clone(&c.wake);
        c.app.confirm_password(&wake);
        c.refresh(&ui);
    });
    on!(on_reconnect, |c, ui| {
        if let Some(idx) = c.app.active_tab {
            let wake = Arc::clone(&c.wake);
            c.app.request_reconnect(idx, &wake);
        }
        c.refresh(&ui);
    });
    on!(on_drag_window, |c, ui| {
        let _ = &c;
        ui.window().with_winit_window(|window| {
            let _ = window.drag_window();
        });
    });
    on!(on_toggle_maximize, |c, ui| {
        let target = !ui.window().is_maximized();
        ui.window().set_maximized(target);
        c.refresh(&ui);
    });
    on!(on_minimize_window, |c, ui| {
        let _ = &c;
        ui.window().set_minimized(true);
    });
    on!(on_close_window, |c, ui| {
        for tab in &mut c.app.tabs {
            tab.close();
        }
        let _ = ui.hide();
        let _ = slint::quit_event_loop();
    });
    on!(on_resize_window, |c, ui, dir| {
        let _ = &c;
        use i_slint_backend_winit::winit::window::ResizeDirection as Dir;
        let direction = match dir {
            0 => Dir::North,
            1 => Dir::South,
            2 => Dir::West,
            3 => Dir::East,
            4 => Dir::NorthWest,
            5 => Dir::NorthEast,
            6 => Dir::SouthWest,
            _ => Dir::SouthEast,
        };
        ui.window().with_winit_window(|window| {
            let _ = window.drag_resize_window(direction);
        });
    });
    on!(on_desktop_pointer, |c, ui, kind, button, x, y| {
        c.handle_desktop_pointer(&ui, kind, button, x, y);
        c.refresh(&ui);
    });
    on!(on_desktop_moved, |c, ui, x, y| {
        c.handle_desktop_moved(&ui, x, y);
    });

    // 带返回值的回调单独接。
    {
        let controller = Rc::clone(&controller);
        ui.on_desktop_scroll(move |dx, dy| controller.borrow_mut().handle_desktop_scroll(dx, dy));
    }
    {
        let controller = Rc::clone(&controller);
        let weak = ui.as_weak();
        ui.on_key_pressed(move |event| {
            let Some(ui) = weak.upgrade() else {
                return false;
            };
            controller.borrow_mut().handle_key(&ui, &event, true)
        });
    }
    {
        let controller = Rc::clone(&controller);
        let weak = ui.as_weak();
        ui.on_key_released(move |event| {
            let Some(ui) = weak.upgrade() else {
                return false;
            };
            controller.borrow_mut().handle_key(&ui, &event, false)
        });
    }

    controller.borrow_mut().refresh(&ui);
    ui.run()?;
    Ok(())
}
