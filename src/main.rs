//! TabDesk 入口：winit 事件循环 + wgpu/egui 渲染。
//!
//! 输入分工（本项目的关键设计）：
//! - 桌面区未捕获时，所有事件交给 egui（连接管理、表单、标签栏）；
//! - 点击远程画面进入捕获后，键盘/鼠标/滚轮在 winit 层被截获，
//!   直接转换成 RDP 输入发给当前标签的会话，不经过 egui；
//! - 按 Esc 或点击画面外退出捕获，退出/切换标签时释放所有按键，
//!   防止远程端卡键。

mod app;
mod keymap;
mod profile;
mod session;
mod ui;

use std::sync::Arc;
use std::time::{Duration, Instant};

use ironrdp::input::{MouseButton, MousePosition, Operation, WheelRotations};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton as WinitMouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use winit::window::{Window, WindowId};

use app::App;

#[derive(Debug)]
enum UserEvent {
    /// 会话状态/画面变化，唤醒 UI 重绘。
    Wake,
}

struct Gfx {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    renderer: egui_wgpu::Renderer,
}

struct Runner {
    app: App,
    wake: Arc<dyn Fn() + Send + Sync>,
    window: Option<Arc<Window>>,
    gfx: Option<Gfx>,
    egui_ctx: egui::Context,
    egui_state: Option<egui_winit::State>,
    cursor_pos: PhysicalPosition<f64>,
    /// 防抖中的远程桌面尺寸调整：(到期时间, 宽, 高)（物理像素）。
    pending_resize: Option<(Instant, u16, u16)>,
    last_sent_resize: Option<(u64, u16, u16)>,
}

impl Runner {
    fn new(proxy: EventLoopProxy<UserEvent>) -> Self {
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = proxy.send_event(UserEvent::Wake);
        });
        Self {
            app: App::new(),
            wake,
            window: None,
            gfx: None,
            egui_ctx: egui::Context::default(),
            egui_state: None,
            cursor_pos: PhysicalPosition::new(0.0, 0.0),
            pending_resize: None,
            last_sent_resize: None,
        }
    }

    fn request_redraw(&self) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn scale_factor(&self) -> f64 {
        self.window
            .as_ref()
            .map(|w| w.scale_factor())
            .unwrap_or(1.0)
    }

    /// 当前光标位置（egui 逻辑坐标）。
    fn cursor_point(&self) -> egui::Pos2 {
        let scale = self.scale_factor() as f32;
        egui::pos2(
            self.cursor_pos.x as f32 / scale,
            self.cursor_pos.y as f32 / scale,
        )
    }

    fn point_in_desktop(&self, point: egui::Pos2) -> bool {
        self.app
            .desktop_rect
            .is_some_and(|rect| rect.contains(point))
    }

    fn point_in_image(&self, point: egui::Pos2) -> bool {
        self.app.image_rect.is_some_and(|rect| rect.contains(point))
    }

    /// 把 egui 逻辑坐标换算成远程桌面坐标（按画面绘制矩形缩放）。
    fn to_remote_position(&self, point: egui::Pos2) -> Option<MousePosition> {
        let image_rect = self.app.image_rect?;
        let session = self.app.tabs.get(self.app.active_tab?)?;
        let (desktop_w, desktop_h) = session.desktop_size()?;
        let rel_x = (point.x - image_rect.min.x) / image_rect.width().max(1.0);
        let rel_y = (point.y - image_rect.min.y) / image_rect.height().max(1.0);
        Some(MousePosition {
            x: (rel_x * desktop_w as f32).clamp(0.0, desktop_w.saturating_sub(1) as f32) as u16,
            y: (rel_y * desktop_h as f32).clamp(0.0, desktop_h.saturating_sub(1) as f32) as u16,
        })
    }

    fn exit_capture(&mut self) {
        if self.app.captured {
            self.app.captured = false;
            if let Some(session) = self.app.active_session() {
                session.release_all();
            }
            self.request_redraw();
        }
    }

    /// 捕获状态下转发一个 winit 输入事件到当前会话。
    /// 返回 true 表示事件已被消费（不交给 egui）。
    fn forward_captured(&mut self, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::KeyboardInput { event, .. } => {
                if event.physical_key == PhysicalKey::Code(KeyCode::Escape)
                    && event.state == ElementState::Pressed
                {
                    self.exit_capture();
                    return true;
                }
                if let PhysicalKey::Code(key_code) = event.physical_key
                    && !keymap::is_modifier(key_code)
                    && let Some(scancode) = keymap::map_key_code(key_code)
                    && let Some(session) = self.app.active_session()
                {
                    let op = match event.state {
                        ElementState::Pressed => Operation::KeyPressed(scancode),
                        ElementState::Released => Operation::KeyReleased(scancode),
                    };
                    session.send_operations([op]);
                }
                true
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                let state: ModifiersState = modifiers.state();
                let ops = [
                    (state.shift_key(), keymap::SHIFT_LEFT),
                    (state.control_key(), keymap::CTRL_LEFT),
                    (state.alt_key(), keymap::ALT_LEFT),
                    (state.super_key(), keymap::SUPER_LEFT),
                ]
                .map(|(pressed, scancode)| {
                    if pressed {
                        Operation::KeyPressed(scancode)
                    } else {
                        Operation::KeyReleased(scancode)
                    }
                });
                if let Some(session) = self.app.active_session() {
                    session.send_operations(ops);
                }
                true
            }
            WindowEvent::CursorMoved { .. } => {
                let point = self.cursor_point();
                if let Some(position) = self.to_remote_position(point)
                    && let Some(session) = self.app.active_session()
                {
                    session.send_operations([Operation::MouseMove(position)]);
                }
                true
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let point = self.cursor_point();
                if *state == ElementState::Pressed && !self.point_in_desktop(point) {
                    // 点击画面外：退出捕获，事件交给 egui 处理。
                    self.exit_capture();
                    return false;
                }
                if let Some(mouse_button) = map_mouse_button(*button) {
                    let position = self.to_remote_position(point);
                    if let Some(session) = self.app.active_session() {
                        let mut ops = Vec::with_capacity(2);
                        if let Some(position) = position {
                            ops.push(Operation::MouseMove(position));
                        }
                        ops.push(match state {
                            ElementState::Pressed => Operation::MouseButtonPressed(mouse_button),
                            ElementState::Released => Operation::MouseButtonReleased(mouse_button),
                        });
                        session.send_operations(ops);
                    }
                }
                true
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let axes = match *delta {
                    MouseScrollDelta::LineDelta(x, y) => {
                        [(f64::from(x) * 100.0, false), (f64::from(y) * 100.0, true)]
                    }
                    MouseScrollDelta::PixelDelta(pos) => [(pos.x, false), (pos.y, true)],
                };
                let ops: Vec<Operation> = axes
                    .into_iter()
                    .filter(|(units, _)| units.abs() > 0.001)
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
            _ => false,
        }
    }

    fn schedule_remote_resize(&mut self) {
        let Some(rect) = self.app.desktop_rect else {
            return;
        };
        let scale = self.scale_factor() as f32;
        let width = (rect.width() * scale).round().clamp(320.0, 65535.0) as u16;
        let height = (rect.height() * scale).round().clamp(240.0, 65535.0) as u16;
        // 防抖：拖动窗口时不连续发 Resize，停下 300ms 后发一次。
        self.pending_resize = Some((Instant::now() + Duration::from_millis(300), width, height));
    }

    fn render(&mut self) {
        let Some(window) = self.window.clone() else {
            return;
        };
        let (Some(gfx), Some(egui_state)) = (&mut self.gfx, &mut self.egui_state) else {
            return;
        };

        let raw_input = egui_state.take_egui_input(&window);
        let ctx = self.egui_ctx.clone();
        let wake = Arc::clone(&self.wake);
        let app = &mut self.app;
        let full_output = ctx.run_ui(raw_input, |ui| {
            ui::show(app, ui, &wake);
        });
        egui_state.handle_platform_output(&window, full_output.platform_output);

        let pixels_per_point = ctx.pixels_per_point();
        let paint_jobs = ctx.tessellate(full_output.shapes, pixels_per_point);
        let screen_descriptor = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [gfx.config.width, gfx.config.height],
            pixels_per_point,
        };

        for (id, deltas) in &full_output.textures_delta.set {
            for delta in deltas {
                gfx.renderer
                    .update_texture(&gfx.device, &gfx.queue, *id, delta);
            }
        }

        let mut encoder = gfx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("tabdesk-encoder"),
            });
        let cmd_buffers = gfx.renderer.update_buffers(
            &gfx.device,
            &gfx.queue,
            &mut encoder,
            &paint_jobs,
            &screen_descriptor,
        );

        let surface_texture = match gfx.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture)
            | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => texture,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                gfx.surface.configure(&gfx.device, &gfx.config);
                window.request_redraw();
                return;
            }
            _ => return,
        };
        let view = surface_texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        {
            let mut render_pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("tabdesk-render-pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: 0.08,
                                g: 0.08,
                                b: 0.09,
                                a: 1.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime();
            gfx.renderer
                .render(&mut render_pass, &paint_jobs, &screen_descriptor);
        }

        gfx.queue
            .submit(cmd_buffers.into_iter().chain([encoder.finish()]));
        gfx.queue.present(surface_texture);

        for id in &full_output.textures_delta.free {
            gfx.renderer.free_texture(id);
        }
    }
}

fn map_mouse_button(button: WinitMouseButton) -> Option<MouseButton> {
    Some(match button {
        WinitMouseButton::Left => MouseButton::Left,
        WinitMouseButton::Right => MouseButton::Right,
        WinitMouseButton::Middle => MouseButton::Middle,
        WinitMouseButton::Back => MouseButton::X1,
        WinitMouseButton::Forward => MouseButton::X2,
        WinitMouseButton::Other(_) => return None,
    })
}

/// egui 默认字体没有中文字形，尝试加载系统 CJK 字体（找不到就用默认，
/// 中文会显示为方框并在日志里提示）。
fn install_cjk_font(ctx: &egui::Context) {
    const CANDIDATES: &[&str] = &[
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\simhei.ttf",
        "/System/Library/Fonts/PingFang.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    ];
    for path in CANDIDATES {
        if let Ok(bytes) = std::fs::read(path) {
            let mut fonts = egui::FontDefinitions::default();
            fonts.font_data.insert(
                "cjk".to_owned(),
                Arc::new(egui::FontData::from_owned(bytes)),
            );
            for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                fonts
                    .families
                    .entry(family)
                    .or_default()
                    .insert(0, "cjk".to_owned());
            }
            ctx.set_fonts(fonts);
            tracing::info!("loaded CJK font from {path}");
            return;
        }
    }
    tracing::warn!("no system CJK font found; Chinese UI text may not render");
}

async fn init_gfx(window: Arc<Window>) -> anyhow::Result<Gfx> {
    let instance = wgpu::Instance::default();
    let surface = instance.create_surface(window.clone())?;
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::default(),
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            ..Default::default()
        })
        .await?;
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("tabdesk-device"),
            ..Default::default()
        })
        .await?;
    let size = window.inner_size();
    let mut config = surface
        .get_default_config(&adapter, size.width.max(1), size.height.max(1))
        .ok_or_else(|| anyhow::anyhow!("surface not supported by adapter"))?;
    // egui 期望非 sRGB 的输出格式（gamma 空间），优先选 Unorm 而非 UnormSrgb。
    let caps = surface.get_capabilities(&adapter);
    if let Some(format) = caps.formats.iter().find(|f| !f.is_srgb()).copied() {
        config.format = format;
    }
    config.present_mode = wgpu::PresentMode::Fifo;
    surface.configure(&device, &config);
    let renderer = egui_wgpu::Renderer::new(
        &device,
        config.format,
        egui_wgpu::RendererOptions::default(),
    );
    Ok(Gfx {
        surface,
        device,
        queue,
        config,
        renderer,
    })
}

impl ApplicationHandler<UserEvent> for Runner {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("TabDesk")
            .with_inner_size(LogicalSize::new(1280.0, 800.0));
        let window = match event_loop.create_window(attrs) {
            Ok(window) => Arc::new(window),
            Err(e) => {
                tracing::error!("failed to create window: {e}");
                event_loop.exit();
                return;
            }
        };
        install_cjk_font(&self.egui_ctx);
        match pollster::block_on(init_gfx(window.clone())) {
            Ok(gfx) => {
                let max_texture_side = gfx.device.limits().max_texture_dimension_2d as usize;
                self.egui_state = Some(egui_winit::State::new(
                    self.egui_ctx.clone(),
                    egui::ViewportId::ROOT,
                    &*window,
                    Some(window.scale_factor() as f32),
                    None,
                    Some(max_texture_side),
                ));
                self.gfx = Some(gfx);
                self.window = Some(window);
                self.request_redraw();
            }
            Err(e) => {
                tracing::error!("failed to initialize wgpu: {e:?}");
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, _event: UserEvent) {
        self.request_redraw();
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match &event {
            WindowEvent::CloseRequested => {
                for tab in &mut self.app.tabs {
                    tab.close();
                }
                event_loop.exit();
                return;
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_pos = *position;
            }
            WindowEvent::Resized(size) => {
                if let Some(gfx) = &mut self.gfx
                    && size.width > 0
                    && size.height > 0
                {
                    gfx.config.width = size.width;
                    gfx.config.height = size.height;
                    gfx.surface.configure(&gfx.device, &gfx.config);
                }
                self.schedule_remote_resize();
                self.request_redraw();
                return;
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                self.schedule_remote_resize();
                self.request_redraw();
                // 继续走 egui 处理（它需要知道新的缩放）。
            }
            WindowEvent::RedrawRequested => {
                self.render();
                return;
            }
            WindowEvent::Focused(false) => {
                self.exit_capture();
            }
            _ => {}
        }

        // 捕获状态：输入事件截获转发，不给 egui。
        if self.app.captured
            && matches!(
                event,
                WindowEvent::KeyboardInput { .. }
                    | WindowEvent::ModifiersChanged(_)
                    | WindowEvent::CursorMoved { .. }
                    | WindowEvent::MouseInput { .. }
                    | WindowEvent::MouseWheel { .. }
            )
            && self.forward_captured(&event)
        {
            return;
        }

        // 未捕获时点击远程画面：进入捕获并把这次点击也发过去。
        if !self.app.captured
            && let WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: WinitMouseButton::Left,
                ..
            } = event
            && self.app.active_tab.is_some()
            && self.point_in_image(self.cursor_point())
        {
            self.app.captured = true;
            self.forward_captured(&event);
            self.request_redraw();
            return;
        }

        if let (Some(window), Some(state)) = (&self.window, &mut self.egui_state) {
            let response = state.on_window_event(window, &event);
            if response.repaint {
                window.request_redraw();
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some((deadline, width, height)) = self.pending_resize {
            if Instant::now() >= deadline {
                self.pending_resize = None;
                let scale_percent = (self.scale_factor() * 100.0).round() as u32;
                if let Some(session) = self.app.active_session() {
                    let key = (session.id, width, height);
                    if self.last_sent_resize != Some(key) {
                        session.resize(width, height, scale_percent);
                        self.last_sent_resize = Some(key);
                    }
                }
                event_loop.set_control_flow(ControlFlow::Wait);
            } else {
                event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
            }
        } else {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "tabdesk=info,wgpu=warn".into()),
        )
        .init();

    let event_loop = EventLoop::<UserEvent>::with_user_event().build()?;
    let proxy = event_loop.create_proxy();
    let mut runner = Runner::new(proxy);
    event_loop.run_app(&mut runner)?;
    Ok(())
}
