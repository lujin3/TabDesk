//! egui 管理界面：顶部标签栏 + 连接卡片页 / 中央远程画面。
//!
//! 交互（mockup v3）：没有左侧连接列表和底部状态栏。顶部只有桌面
//! tab 和一个 ＋；点 ＋ 打开「新连接」卡片页，点卡片直接连接；
//! 切到远程桌面 tab 时画面占满中央区。全屏时顶栏隐藏，鼠标移到
//! 窗口顶部唤出浮层顶栏（不改变画面区尺寸）。
//!
//! 顶栏即自定义标题栏（Windows/Linux 无系统装饰，见 main.rs）：
//! 空白处拖动移窗、双击切换最大化，右侧带最小化/最大化/关闭；
//! macOS 保留原生装饰，顶栏不画窗口控制按钮。全屏浮层里也不画。
//!
//! 注意：远程画面的键盘/鼠标不在这里处理——桌面区捕获时由 main.rs
//! 在 winit 层截获原始事件直接发给会话；egui 只画画面和管理控件。
//! 捕获时 egui 收不到 pointer 位置，全屏唤出靠 main.rs 写入的
//! `app.pointer_pos`。

use std::sync::Arc;

use crate::app::{App, ProfileForm, WindowAction, capture_hint_visible};

// 清爽亮色主题令牌。
const BG: egui::Color32 = egui::Color32::from_rgb(0xf4, 0xf6, 0xf8);
const PANEL: egui::Color32 = egui::Color32::from_rgb(0xff, 0xff, 0xff);
const CARD: egui::Color32 = egui::Color32::from_rgb(0xff, 0xff, 0xff);
const CARD_HOVER: egui::Color32 = egui::Color32::from_rgb(0xf7, 0xf9, 0xfc);
const BORDER: egui::Color32 = egui::Color32::from_rgb(0xe3, 0xe8, 0xf0);
const PRIMARY: egui::Color32 = egui::Color32::from_rgb(0x39, 0x74, 0xe8);
const ACCENT_SOFT: egui::Color32 = egui::Color32::from_rgb(0xea, 0xf1, 0xff);
const TEXT: egui::Color32 = egui::Color32::from_rgb(0x17, 0x20, 0x33);
const MUTED: egui::Color32 = egui::Color32::from_rgb(0x66, 0x70, 0x85);
const FAINT: egui::Color32 = egui::Color32::from_rgb(0x98, 0xa2, 0xb3);
const GREEN: egui::Color32 = egui::Color32::from_rgb(0x21, 0x96, 0x53);
const WARNING: egui::Color32 = egui::Color32::from_rgb(0xc9, 0x89, 0x18);
const RED: egui::Color32 = egui::Color32::from_rgb(0xc8, 0x3b, 0x47);
const TAB_BG: egui::Color32 = egui::Color32::from_rgb(0xf7, 0xf9, 0xfc);
const TAB_ACTIVE: egui::Color32 = ACCENT_SOFT;
/// 远程画面 letterbox 区背景，承托远程桌面深色内容。
const DESKTOP_BG: egui::Color32 = egui::Color32::from_rgb(0x17, 0x1b, 0x22);
const DANGER_SOFT: egui::Color32 = egui::Color32::from_rgb(0xff, 0xf0, 0xf1);
const SUCCESS_SOFT: egui::Color32 = egui::Color32::from_rgb(0xec, 0xf8, 0xf0);

const AVATAR_COLORS: [egui::Color32; 6] = [
    egui::Color32::from_rgb(0x4f, 0x8c, 0xff),
    egui::Color32::from_rgb(0x0e, 0xa5, 0xa4),
    egui::Color32::from_rgb(0xf5, 0x9e, 0x0b),
    egui::Color32::from_rgb(0x7c, 0x5c, 0xff),
    egui::Color32::from_rgb(0xec, 0x48, 0x99),
    egui::Color32::from_rgb(0x22, 0xc5, 0x5e),
];

pub fn show(app: &mut App, ui: &mut egui::Ui, wake: &Arc<dyn Fn() + Send + Sync>) {
    apply_theme(ui.ctx());

    // 全屏：顶栏默认隐藏，鼠标到窗口顶部唤出浮层（overlay，
    // 不占中央区，远程分辨率不抖动）；离开顶栏区域后隐藏。
    let pointer_y = app
        .pointer_pos
        .map(|p| p.y)
        .or_else(|| ui.ctx().pointer_hover_pos().map(|p| p.y));
    let reveal_top = pointer_y.is_some_and(|y| y < 42.0);
    if app.fullscreen {
        if reveal_top {
            let width = ui.ctx().content_rect().width();
            egui::Area::new(egui::Id::unique("fullscreen-top-bar"))
                .fixed_pos(egui::pos2(0.0, 0.0))
                .order(egui::Order::Foreground)
                .show(ui.ctx(), |ui| {
                    egui::Frame::new()
                        .fill(PANEL)
                        .stroke(egui::Stroke::new(1.0, BORDER))
                        .inner_margin(egui::Margin::symmetric(12, 4))
                        .show(ui, |ui| {
                            ui.set_width(width - 24.0);
                            tab_bar(app, ui, wake);
                        });
                });
        }
    } else {
        egui::Panel::top("tabs")
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .stroke(egui::Stroke::new(1.0, BORDER))
                    .inner_margin(egui::Margin::symmetric(12, 7)),
            )
            .show(ui, |ui| tab_bar(app, ui, wake));
    }

    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(BG))
        .show(ui, |ui| {
            if app.show_home {
                // 连接页也记录画面区大小：新连接的初始桌面尺寸按它定，
                // 不然会用默认值，远程比例和窗口对不上、两侧留黑边。
                let rect = ui.available_rect_before_wrap();
                let ppp = ui.ctx().pixels_per_point();
                app.desktop_size_px = (
                    (rect.width() * ppp).round().clamp(320.0, 65535.0) as u16,
                    (rect.height() * ppp).round().clamp(240.0, 65535.0) as u16,
                );
                home(app, ui, wake);
            } else {
                desktop(app, ui, wake);
            }
        });

    profile_form_window(app, ui);
    password_window(app, ui, wake);
}

/// 亮色主题：每帧幂等设置 Style/Visuals（不重建字体）。
fn apply_theme(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Light);
    ctx.global_style_mut(|style| {
        let v = &mut style.visuals;
        v.dark_mode = false;
        v.override_text_color = Some(TEXT);
        v.weak_text_color = Some(MUTED);
        v.panel_fill = PANEL;
        v.window_fill = egui::Color32::from_rgb(0xff, 0xff, 0xff);
        v.window_stroke = egui::Stroke::new(1.0, BORDER);
        v.window_corner_radius = egui::CornerRadius::same(14);
        v.menu_corner_radius = egui::CornerRadius::same(10);
        v.extreme_bg_color = egui::Color32::from_rgb(0xff, 0xff, 0xff);
        v.faint_bg_color = CARD;
        v.hyperlink_color = PRIMARY;
        v.error_fg_color = RED;
        v.warn_fg_color = WARNING;
        v.selection.bg_fill = PRIMARY;
        v.selection.stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = egui::CornerRadius::same(9);
            w.fg_stroke = egui::Stroke::new(1.0, TEXT);
        }
        v.widgets.inactive.bg_fill = TAB_BG;
        v.widgets.inactive.weak_bg_fill = TAB_BG;
        v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, BORDER);
        v.widgets.hovered.bg_fill = ACCENT_SOFT;
        v.widgets.hovered.weak_bg_fill = ACCENT_SOFT;
        v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, PRIMARY);
        v.widgets.active.bg_fill = ACCENT_SOFT;
        v.widgets.active.weak_bg_fill = ACCENT_SOFT;
        v.widgets.active.bg_stroke = egui::Stroke::new(1.0, PRIMARY);
        v.widgets.noninteractive.bg_fill = PANEL;
        v.widgets.noninteractive.weak_bg_fill = PANEL;
        v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, BORDER);
        v.widgets.open.bg_fill = TAB_ACTIVE;
        v.widgets.open.weak_bg_fill = TAB_ACTIVE;
        v.widgets.open.bg_stroke = egui::Stroke::new(1.0, BORDER);
        v.warn_fg_color = egui::Color32::from_rgb(0xd9, 0x77, 0x06);

        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.window_margin = egui::Margin::same(18);
        use egui::{FontFamily::Proportional, FontId, TextStyle};
        style
            .text_styles
            .insert(TextStyle::Body, FontId::new(14.0, Proportional));
        style
            .text_styles
            .insert(TextStyle::Button, FontId::new(13.5, Proportional));
        style
            .text_styles
            .insert(TextStyle::Heading, FontId::new(23.0, Proportional));
        style
            .text_styles
            .insert(TextStyle::Small, FontId::new(12.0, Proportional));
    });
}

/// 是否自定义标题栏（与 main.rs 的 decorations 设置一致）：
/// macOS 保留原生装饰和红绿灯，顶栏只是普通工具栏。
const CUSTOM_TITLEBAR: bool = cfg!(not(target_os = "macos"));

fn tab_bar(app: &mut App, ui: &mut egui::Ui, _wake: &Arc<dyn Fn() + Send + Sync>) {
    // 标题栏拖动：先在整行背景注册 interact，控件后画、优先响应；
    // 最后用按下位置排除控件区域，避免点 tab/按钮时误触发拖动/双击。
    // 只取顶栏行高，不能用整个可用区，否则 interact 会盖住中央区。
    let avail = ui.available_rect_before_wrap();
    let bar_rect = egui::Rect::from_min_size(avail.min, egui::vec2(avail.width(), 28.0));
    let drag_response = if CUSTOM_TITLEBAR && !app.fullscreen {
        Some(ui.interact(
            bar_rect,
            egui::Id::unique("titlebar-drag"),
            egui::Sense::click_and_drag(),
        ))
    } else {
        None
    };
    let mut control_rects: Vec<egui::Rect> = Vec::new();

    ui.horizontal(|ui| {
        // Logo 块。
        let (logo_rect, _) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::hover());
        control_rects.push(logo_rect);
        let painter = ui.painter();
        painter.rect_filled(logo_rect, 7.0, PRIMARY);
        painter.text(
            logo_rect.center(),
            egui::Align2::CENTER_CENTER,
            "T",
            egui::FontId::proportional(14.0),
            egui::Color32::WHITE,
        );

        let mut switch_to: Option<usize> = None;
        let mut close: Option<usize> = None;
        for (idx, session) in app.tabs.iter().enumerate() {
            let is_active = !app.show_home && app.active_tab == Some(idx);
            let dot_color = if session.status().is_connected() {
                GREEN
            } else if session.status().is_terminal() {
                RED
            } else {
                FAINT
            };
            // 自定义 tab：状态点颜色 + 标题，高亮底色。
            let font = egui::FontId::proportional(14.0);
            let text_color = if is_active { TEXT } else { MUTED };
            let max_title_width = (ui.available_width() - 150.0).clamp(72.0, 180.0);
            let galley =
                ui.painter()
                    .layout(session.title.clone(), font, text_color, max_title_width);
            let tab_size = egui::vec2(galley.size().x + 36.0, 28.0);
            let (tab_rect, tab_response) = ui.allocate_exact_size(tab_size, egui::Sense::click());
            control_rects.push(tab_rect);
            let painter = ui.painter_at(tab_rect);
            painter.rect_filled(tab_rect, 8.0, if is_active { TAB_ACTIVE } else { TAB_BG });
            if is_active {
                painter.rect_stroke(
                    tab_rect,
                    8.0,
                    egui::Stroke::new(1.0, PRIMARY),
                    egui::StrokeKind::Inside,
                );
            }
            painter.circle_filled(
                egui::pos2(tab_rect.min.x + 13.0, tab_rect.center().y),
                3.5,
                dot_color,
            );
            painter.galley(
                egui::pos2(
                    tab_rect.min.x + 22.0,
                    tab_rect.center().y - galley.size().y / 2.0,
                ),
                galley,
                text_color,
            );
            if tab_response
                .on_hover_text(format!(
                    "{}:{} · {}",
                    session.profile.host,
                    session.profile.port,
                    session.status().label()
                ))
                .clicked()
            {
                switch_to = Some(idx);
            }
            let close_response = ui.add(
                egui::Button::new(egui::RichText::new("×").color(MUTED))
                    .fill(egui::Color32::TRANSPARENT)
                    .stroke(egui::Stroke::NONE)
                    .corner_radius(7.0)
                    .min_size(egui::vec2(28.0, 28.0)),
            );
            control_rects.push(close_response.rect);
            if close_response.on_hover_text("关闭标签").clicked() {
                close = Some(idx);
            }
        }
        if let Some(idx) = switch_to {
            app.switch_tab(idx);
        }
        if let Some(idx) = close {
            app.close_tab(idx);
        }

        // 「新连接」页作为高亮 tab 显示在桌面 tabs 后面。
        if app.show_home {
            let response = ui.add(
                egui::Button::new(egui::RichText::new("新连接").color(TEXT))
                    .fill(ACCENT_SOFT)
                    .stroke(egui::Stroke::new(1.0, PRIMARY))
                    .corner_radius(8.0),
            );
            control_rects.push(response.rect);
            if !app.tabs.is_empty() {
                let back = ui.add(
                    egui::Button::new(egui::RichText::new("×").color(MUTED))
                        .fill(egui::Color32::TRANSPARENT)
                        .stroke(egui::Stroke::NONE)
                        .corner_radius(7.0),
                );
                control_rects.push(back.rect);
                if back.on_hover_text("回到当前桌面").clicked() {
                    app.show_home = false;
                }
            }
        }

        // ＋ 打开新连接页。
        let plus = ui.add(
            egui::Button::new(
                egui::RichText::new("＋")
                    .color(egui::Color32::WHITE)
                    .size(16.0),
            )
            .fill(PRIMARY)
            .stroke(egui::Stroke::NONE)
            .corner_radius(8.0)
            .min_size(egui::vec2(28.0, 28.0)),
        );
        control_rects.push(plus.rect);
        if plus.on_hover_text("新连接").clicked() {
            app.show_home = true;
        }

        // 右侧：窗口控制按钮在最右（全屏/macOS 不画），
        // 工具按钮只在远程桌面页显示。
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if CUSTOM_TITLEBAR && !app.fullscreen {
                if window_button(ui, "×", true, &mut control_rects)
                    .on_hover_text("关闭")
                    .clicked()
                {
                    app.window_action = Some(WindowAction::Close);
                }
                let (icon, tip) = if app.maximized {
                    ("❐", "还原")
                } else {
                    ("□", "最大化")
                };
                if window_button(ui, icon, false, &mut control_rects)
                    .on_hover_text(tip)
                    .clicked()
                {
                    app.window_action = Some(WindowAction::ToggleMaximize);
                }
                if window_button(ui, "—", false, &mut control_rects)
                    .on_hover_text("最小化")
                    .clicked()
                {
                    app.window_action = Some(WindowAction::Minimize);
                }
                ui.add_space(8.0);
            }
        });
    });

    // 拖动/双击只认按下位置在空白区的：控件区域不触发。
    if let Some(response) = drag_response {
        let press_origin = ui.input(|i| i.pointer.press_origin());
        let on_blank =
            press_origin.is_some_and(|pos| !control_rects.iter().any(|rect| rect.contains(pos)));
        if on_blank && response.drag_started() {
            app.window_action = Some(WindowAction::Drag);
        } else if on_blank && response.double_clicked() {
            app.window_action = Some(WindowAction::ToggleMaximize);
        }
    }
}

/// 标题栏窗口控制按钮（最小化/最大化/关闭）：透明底，hover 高亮，
/// 关闭按钮 hover 红色。
fn window_button(
    ui: &mut egui::Ui,
    icon: &str,
    is_close: bool,
    control_rects: &mut Vec<egui::Rect>,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(40.0, 28.0), egui::Sense::click());
    control_rects.push(rect);
    let painter = ui.painter_at(rect);
    if response.hovered() {
        painter.rect_filled(
            rect,
            6.0,
            if is_close {
                egui::Color32::from_rgb(0xc8, 0x3b, 0x47)
            } else {
                TAB_BG
            },
        );
    }
    let color = if response.hovered() && is_close {
        egui::Color32::WHITE
    } else {
        MUTED
    };
    let center = rect.center();
    let stroke = egui::Stroke::new(1.4, color);
    match icon {
        "—" => {
            painter.line_segment(
                [
                    center + egui::vec2(-5.0, 4.0),
                    center + egui::vec2(5.0, 4.0),
                ],
                stroke,
            );
        }
        "□" => {
            painter.rect_stroke(
                egui::Rect::from_center_size(center, egui::vec2(10.0, 10.0)),
                1.0,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        "❐" => {
            let back =
                egui::Rect::from_center_size(center + egui::vec2(-2.0, 2.0), egui::vec2(8.0, 8.0));
            let front =
                egui::Rect::from_center_size(center + egui::vec2(2.0, -2.0), egui::vec2(8.0, 8.0));
            painter.rect_stroke(back, 1.0, stroke, egui::StrokeKind::Inside);
            painter.rect_stroke(front, 1.0, stroke, egui::StrokeKind::Inside);
        }
        _ => {
            painter.line_segment(
                [
                    center + egui::vec2(-4.0, -4.0),
                    center + egui::vec2(4.0, 4.0),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    center + egui::vec2(4.0, -4.0),
                    center + egui::vec2(-4.0, 4.0),
                ],
                stroke,
            );
        }
    }
    response
}

/// 连接卡片页（点 ＋ 打开）。
fn home(app: &mut App, ui: &mut egui::Ui, wake: &Arc<dyn Fn() + Send + Sync>) {
    // 连接页不参与桌面捕获判断。
    app.desktop_rect = None;
    app.image_rect = None;

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // 内容居中限宽，宽屏时左右留白均衡。
            let content_w = (ui.available_width() - 64.0).clamp(320.0, 1040.0);
            let side = ((ui.available_width() - content_w) / 2.0).max(0.0);
            ui.horizontal(|ui| {
                ui.add_space(side);
                ui.vertical(|ui| {
                    ui.set_width(content_w);
                    ui.add_space(34.0);
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new("连接").size(24.0).strong().color(TEXT));
                            ui.add_space(2.0);
                            ui.colored_label(
                                MUTED,
                                egui::RichText::new("点击卡片打开远程桌面").size(13.5),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Max), |ui| {
                            ui.colored_label(
                                FAINT,
                                egui::RichText::new(format!("{} 个连接", app.store.profiles.len()))
                                    .size(13.0),
                            );
                        });
                    });
                    if let Some(hint) = &app.secret_unavailable {
                        ui.add_space(8.0);
                        error_banner(ui, hint);
                    }
                    if let Some(message) = &app.message {
                        ui.add_space(8.0);
                        error_banner(ui, message);
                    }
                    ui.add_space(28.0);
                    card_grid(app, ui, wake, content_w);
                    ui.add_space(40.0);
                });
            });
        });
}

enum CardAction {
    Open(String),
    Switch(usize),
    Edit(String),
    Delete(String),
    New,
}

fn card_grid(app: &mut App, ui: &mut egui::Ui, wake: &Arc<dyn Fn() + Send + Sync>, content_w: f32) {
    const CARD_W: f32 = 300.0;
    const CARD_H: f32 = 132.0;
    const GAP: f32 = 16.0;

    let cols = (((content_w + GAP) / (CARD_W + GAP)).floor() as usize).max(1);
    let total = app.store.profiles.len() + 1; // + 新增卡片
    let mut action: Option<CardAction> = None;

    for row_start in (0..total).step_by(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for i in row_start..(row_start + cols).min(total) {
                if i < app.store.profiles.len() {
                    if let Some(a) = profile_card(app, ui, i, egui::vec2(CARD_W, CARD_H)) {
                        action = Some(a);
                    }
                } else if new_card(ui, egui::vec2(CARD_W, CARD_H)) {
                    action = Some(CardAction::New);
                }
            }
        });
        ui.add_space(GAP);
    }

    match action {
        Some(CardAction::Open(id)) => app.request_connect(&id, wake),
        Some(CardAction::Switch(idx)) => app.switch_tab(idx),
        Some(CardAction::Edit(id)) => {
            if let Some(profile) = app.store.profiles.iter().find(|p| p.id == id) {
                app.form = Some(ProfileForm::from_profile(profile));
            }
        }
        Some(CardAction::Delete(id)) => app.delete_profile(&id),
        Some(CardAction::New) => app.form = Some(ProfileForm::default()),
        None => {}
    }
}

fn profile_card(
    app: &App,
    ui: &mut egui::Ui,
    index: usize,
    size: egui::Vec2,
) -> Option<CardAction> {
    let profile = &app.store.profiles[index];
    let open_tab = app.tabs.iter().position(|s| s.profile.id == profile.id);
    let connected = open_tab.is_some_and(|idx| app.tabs[idx].status().is_connected());
    let remembered = app.remembered.contains(&profile.id);

    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let painter = ui.painter_at(rect);
    let fill = if response.hovered() { CARD_HOVER } else { CARD };
    painter.rect_filled(rect, 14.0, fill);
    let border = if open_tab.is_some() {
        egui::Color32::from_rgb(0x9d, 0xbe, 0xff)
    } else if response.hovered() {
        egui::Color32::from_rgb(0xc3, 0xca, 0xd8)
    } else {
        BORDER
    };
    painter.rect_stroke(
        rect,
        14.0,
        egui::Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );

    // 第一行：头像块 + 名称（状态点在名称右侧）+ 右上角文字按钮。
    let avatar =
        egui::Rect::from_min_size(rect.min + egui::vec2(16.0, 16.0), egui::vec2(36.0, 36.0));
    let hash = profile.id.bytes().fold(0usize, |acc, b| {
        acc.wrapping_mul(31).wrapping_add(b as usize)
    });
    painter.rect_filled(avatar, 10.0, AVATAR_COLORS[hash % AVATAR_COLORS.len()]);
    let initial = profile.title().chars().next().unwrap_or('?').to_string();
    painter.text(
        avatar.center(),
        egui::Align2::CENTER_CENTER,
        initial,
        egui::FontId::proportional(16.0),
        egui::Color32::WHITE,
    );

    let name_max_width = (size.x - 142.0).max(72.0);
    let name_galley = painter.layout(
        profile.title().to_owned(),
        egui::FontId::proportional(15.0),
        TEXT,
        name_max_width,
    );
    let name_pos = rect.min + egui::vec2(64.0, 15.0);
    let name_width = name_galley.size().x;
    painter.galley(name_pos, name_galley, TEXT);
    painter.circle_filled(
        rect.min + egui::vec2(68.0 + name_max_width.min(name_width), 23.0),
        4.0,
        if connected { GREEN } else { FAINT },
    );

    let host_rect = egui::Rect::from_min_size(
        rect.min + egui::vec2(64.0, 39.0),
        egui::vec2((size.x - 82.0).max(100.0), 18.0),
    );
    painter.text(
        host_rect.left_top(),
        egui::Align2::LEFT_TOP,
        truncate(&format!("{}:{}", profile.host, profile.port), 40),
        egui::FontId::proportional(12.5),
        MUTED,
    );

    // 分隔线 + 元信息区：右侧为已打开徽章，账号区域按剩余宽度截断。
    painter.line_segment(
        [
            rect.min + egui::vec2(16.0, 72.0),
            rect.min + egui::vec2(size.x - 16.0, 72.0),
        ],
        egui::Stroke::new(1.0, BORDER),
    );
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
    let account_width = if open_tab.is_some() {
        size.x - 126.0
    } else {
        size.x - 32.0
    };
    if !meta.is_empty() {
        let galley = painter.layout(
            meta,
            egui::FontId::proportional(12.0),
            MUTED,
            account_width.max(80.0),
        );
        painter.galley(rect.min + egui::vec2(16.0, 94.0), galley, MUTED);
    }
    if open_tab.is_some() {
        let badge = egui::Rect::from_min_size(
            rect.min + egui::vec2(size.x - 102.0, 91.0),
            egui::vec2(86.0, 24.0),
        );
        painter.rect_filled(badge, 12.0, SUCCESS_SOFT);
        painter.text(
            badge.center(),
            egui::Align2::CENTER_CENTER,
            "已打开 · 切换",
            egui::FontId::proportional(11.5),
            GREEN,
        );
    }

    // 右上角文字按钮后注册，保证操作优先于整卡片点击。
    let mut action = None;
    for (label, hover_color, make_action) in [
        ("编辑", TEXT, CardAction::Edit as fn(String) -> CardAction),
        ("删除", RED, CardAction::Delete as fn(String) -> CardAction),
    ] {
        let btn_rect = egui::Rect::from_min_size(
            rect.min
                + egui::vec2(
                    if label == "编辑" {
                        size.x - 88.0
                    } else {
                        size.x - 48.0
                    },
                    12.0,
                ),
            egui::vec2(40.0, 28.0),
        );
        let btn = ui.interact(
            btn_rect,
            ui.scope_id().with((&profile.id, label)),
            egui::Sense::click(),
        );
        if btn.hovered() {
            painter.rect_filled(btn_rect, 7.0, TAB_BG);
        }
        painter.text(
            btn_rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(12.5),
            if btn.hovered() { hover_color } else { MUTED },
        );
        if btn.clicked() {
            action = Some(make_action(profile.id.clone()));
        }
    }
    if action.is_none() && response.clicked() {
        action = Some(match open_tab {
            Some(idx) => CardAction::Switch(idx),
            None => CardAction::Open(profile.id.clone()),
        });
    }
    action
}

fn new_card(ui: &mut egui::Ui, size: egui::Vec2) -> bool {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let painter = ui.painter_at(rect);
    let hovered = response.hovered();
    painter.rect_filled(rect, 14.0, if hovered { CARD_HOVER } else { BG });
    // 虚线边框：egui 无现成虚线矩形，用小段线模拟四边。
    let stroke = egui::Stroke::new(
        1.2,
        if hovered {
            PRIMARY
        } else {
            egui::Color32::from_rgb(0xc3, 0xca, 0xd8)
        },
    );
    let dash = |from: egui::Pos2, to: egui::Pos2| {
        let len = from.distance(to);
        let dir = (to - from) / len.max(1.0);
        let mut t = 0.0;
        while t < len {
            let end = (t + 7.0).min(len);
            painter.line_segment([from + dir * t, from + dir * end], stroke);
            t += 12.0;
        }
    };
    dash(rect.left_top(), rect.right_top());
    dash(rect.right_top(), rect.right_bottom());
    dash(rect.right_bottom(), rect.left_bottom());
    dash(rect.left_bottom(), rect.left_top());
    painter.text(
        rect.center() - egui::vec2(0.0, 15.0),
        egui::Align2::CENTER_CENTER,
        "+",
        egui::FontId::proportional(28.0),
        if hovered { PRIMARY } else { MUTED },
    );
    painter.text(
        rect.center() + egui::vec2(0.0, 19.0),
        egui::Align2::CENTER_CENTER,
        "新增连接",
        egui::FontId::proportional(14.0),
        if hovered { TEXT } else { MUTED },
    );
    response.clicked()
}

fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_owned()
    } else {
        let mut out: String = s.chars().take(max_chars).collect();
        out.push('…');
        out
    }
}

fn desktop(app: &mut App, ui: &mut egui::Ui, wake: &Arc<dyn Fn() + Send + Sync>) {
    let rect = ui.available_rect_before_wrap();
    app.desktop_rect = Some(rect);
    let ppp = ui.ctx().pixels_per_point();
    app.desktop_size_px = (
        (rect.width() * ppp).round().clamp(320.0, 65535.0) as u16,
        (rect.height() * ppp).round().clamp(240.0, 65535.0) as u16,
    );

    let Some(idx) = app.active_tab else {
        app.image_rect = None;
        ui.centered_and_justified(|ui| {
            ui.colored_label(MUTED, "点顶部 ＋ 选择一个连接打开远程桌面。");
        });
        return;
    };
    let Some(session) = app.tabs.get(idx) else {
        app.image_rect = None;
        return;
    };

    // 把最新帧同步到 egui 纹理（只在帧版本变化时转换/上传）。
    let (frame_version, frame_size) = {
        let state = session.shared.lock().expect("shared state poisoned");
        (
            state.frame_version,
            state.frame.as_ref().map(|f| (f.width, f.height)),
        )
    };
    let session_id = session.id;
    if frame_size.is_some()
        && (app.texture_tab_id != Some(session_id) || app.texture_frame_version != frame_version)
    {
        let image = {
            let state = session.shared.lock().expect("shared state poisoned");
            state.frame.as_ref().map(|frame| {
                let pixels: Vec<egui::Color32> = frame
                    .buffer
                    .iter()
                    .map(|&px| {
                        egui::Color32::from_rgb(
                            ((px >> 16) & 0xFF) as u8,
                            ((px >> 8) & 0xFF) as u8,
                            (px & 0xFF) as u8,
                        )
                    })
                    .collect();
                egui::ColorImage::new([frame.width as usize, frame.height as usize], pixels)
            })
        };
        if let Some(image) = image {
            match &mut app.texture {
                Some(texture) if app.texture_tab_id == Some(session_id) => {
                    texture.set(image, egui::TextureOptions::LINEAR);
                }
                _ => {
                    app.texture = Some(ui.ctx().load_texture(
                        format!("tabdesk-desktop-{session_id}"),
                        image,
                        egui::TextureOptions::LINEAR,
                    ));
                }
            }
            app.texture_tab_id = Some(session_id);
            app.texture_frame_version = frame_version;
        }
    }

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, DESKTOP_BG);

    let Some((frame_w, frame_h)) = frame_size else {
        app.image_rect = None;
        let status = session.status();
        if matches!(status, crate::session::SessionStatus::Connecting) {
            ui.centered_and_justified(|ui| {
                ui.vertical_centered(|ui| {
                    ui.add(egui::Spinner::new().size(24.0));
                    ui.add_space(10.0);
                    ui.colored_label(egui::Color32::WHITE, "正在连接…");
                });
            });
        } else {
            let painter = ui.painter();
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                status.label(),
                egui::FontId::proportional(15.0),
                egui::Color32::WHITE,
            );
        }
        return;
    };

    // 保持宽高比，居中绘制；image_rect 供鼠标坐标换算。
    let scale = (rect.width() / frame_w as f32).min(rect.height() / frame_h as f32);
    let size = egui::vec2(frame_w as f32 * scale, frame_h as f32 * scale);
    let image_rect = egui::Rect::from_center_size(rect.center(), size);
    app.image_rect = Some(image_rect);

    if let Some(texture) = &app.texture {
        painter.image(
            texture.id(),
            image_rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    }
    if app.captured
        && app
            .captured_at
            .is_some_and(|started| capture_hint_visible(started, std::time::Instant::now()))
    {
        let hint_rect = egui::Rect::from_center_size(
            egui::pos2(rect.center().x, rect.bottom() - 34.0),
            egui::vec2(248.0, 36.0),
        );
        painter.rect_filled(
            hint_rect,
            9.0,
            egui::Color32::from_rgba_unmultiplied(0x20, 0x27, 0x32, 220),
        );
        painter.text(
            hint_rect.center(),
            egui::Align2::CENTER_CENTER,
            "正在控制远程桌面 · 按 Esc 退出",
            egui::FontId::proportional(12.5),
            egui::Color32::WHITE,
        );
    }

    // 已断开/失败时在画面上盖一层状态提示（最后一帧保留在下面）。
    let status = session.status();
    if status.is_terminal() {
        painter.rect_filled(
            rect,
            0.0,
            egui::Color32::from_rgba_unmultiplied(0x11, 0x15, 0x1d, 0xc0),
        );
        let label = status.label().to_owned();
        egui::Area::new(egui::Id::unique(("reconnect-overlay", session_id)))
            .fixed_pos(rect.center() - egui::vec2(110.0, 52.0))
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                ui.set_width(220.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new(label)
                            .size(17.0)
                            .color(egui::Color32::WHITE),
                    );
                    ui.add_space(12.0);
                    let btn = ui.add(
                        egui::Button::new(egui::RichText::new("重连").color(egui::Color32::WHITE))
                            .fill(PRIMARY)
                            .stroke(egui::Stroke::NONE)
                            .corner_radius(10.0)
                            .min_size(egui::vec2(120.0, 36.0)),
                    );
                    if btn.clicked() {
                        app.request_reconnect(idx, wake);
                    }
                });
            });
        return;
    }
}

fn error_banner(ui: &mut egui::Ui, message: &str) {
    egui::Frame::new()
        .fill(DANGER_SOFT)
        .stroke(egui::Stroke::new(
            1.0,
            egui::Color32::from_rgb(0xf1, 0xc8, 0xcc),
        ))
        .corner_radius(8.0)
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.colored_label(RED, message);
        });
}

fn field(ui: &mut egui::Ui, label: &str, value: &mut String) {
    ui.colored_label(MUTED, egui::RichText::new(label).size(12.5));
    ui.add(
        egui::TextEdit::singleline(value)
            .desired_width(f32::INFINITY)
            .min_size(egui::vec2(0.0, 32.0)),
    );
    ui.add_space(4.0);
}

fn profile_form_window(app: &mut App, ui: &mut egui::Ui) {
    let Some(form) = &mut app.form else {
        return;
    };
    let editing_id = form.editing_id.clone();
    let title = if editing_id.is_some() {
        "编辑连接"
    } else {
        "新增连接"
    };
    let remembered = editing_id
        .as_ref()
        .is_some_and(|id| app.remembered.contains(id));
    let mut open = true;
    let mut save = false;
    let mut cancel = false;
    let mut clear_password = false;
    egui::Window::new(title)
        .collapsible(false)
        .resizable(false)
        .open(&mut open)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .default_width(340.0)
        .show(ui.ctx(), |ui| {
            ui.set_width(340.0);
            ui.colored_label(FAINT, "桌面尺寸自动跟随窗口，不用填");
            ui.add_space(8.0);
            field(ui, "名称", &mut form.name);
            field(ui, "主机", &mut form.host);
            ui.horizontal(|ui| {
                let available = ui.available_width();
                ui.vertical(|ui| {
                    ui.set_width(available * 0.64);
                    field(ui, "用户名", &mut form.username);
                });
                ui.vertical(|ui| {
                    ui.set_width((available * 0.36 - 8.0).max(96.0));
                    field(ui, "端口", &mut form.port);
                });
            });
            field(ui, "域（可空）", &mut form.domain);
            if remembered
                && ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new("清除记住的密码").color(RED).size(12.5),
                        )
                        .fill(egui::Color32::TRANSPARENT)
                        .stroke(egui::Stroke::NONE),
                    )
                    .clicked()
            {
                clear_password = true;
            }
            if let Some(message) = &app.message {
                error_banner(ui, message);
            }
            ui.add_space(8.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(egui::RichText::new("保存").color(egui::Color32::WHITE))
                            .fill(PRIMARY)
                            .stroke(egui::Stroke::NONE)
                            .corner_radius(9.0)
                            .min_size(egui::vec2(76.0, 34.0)),
                    )
                    .clicked()
                {
                    save = true;
                }
                if ui
                    .add(egui::Button::new("取消").min_size(egui::vec2(76.0, 34.0)))
                    .clicked()
                {
                    cancel = true;
                }
            });
        });

    if clear_password && let Some(id) = &editing_id {
        app.forget_password(id);
    }
    if cancel || !open {
        app.form = None;
        return;
    }
    if save {
        // 先克隆草稿再改 app，避免借用冲突。
        let form = app.form.clone().expect("form checked above");
        match form.to_profile() {
            Ok(profile) => {
                if let Some(existing) = app.store.profiles.iter_mut().find(|p| p.id == profile.id) {
                    *existing = profile.clone();
                } else {
                    app.store.profiles.push(profile.clone());
                }
                app.form = None;
                app.message = None;
                app.save_profiles();
            }
            Err(e) => {
                app.message = Some(e);
            }
        }
    }
}

fn password_window(app: &mut App, ui: &mut egui::Ui, wake: &Arc<dyn Fn() + Send + Sync>) {
    let Some(prompt) = app.password_prompt.clone() else {
        return;
    };
    let Some(profile) = app
        .store
        .profiles
        .iter()
        .find(|p| p.id == prompt.profile_id)
        .cloned()
        .or_else(|| {
            // 配置已被删但标签还在（重连场景）：用标签里存的那份。
            prompt
                .reconnect_tab
                .and_then(|idx| app.tabs.get(idx))
                .map(|s| s.profile.clone())
        })
    else {
        app.password_prompt = None;
        return;
    };

    let mut open = true;
    let mut connect = false;
    let mut cancel = false;
    let title = if prompt.reconnect_tab.is_some() {
        format!("重连 {}", profile.title())
    } else {
        format!("连接 {}", profile.title())
    };
    let account = if profile.domain.trim().is_empty() {
        profile.username.clone()
    } else {
        format!("{}\\{}", profile.domain, profile.username)
    };
    egui::Window::new(title)
        .collapsible(false)
        .resizable(false)
        .open(&mut open)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .default_width(340.0)
        .show(ui.ctx(), |ui| {
            ui.set_width(340.0);
            ui.colored_label(
                MUTED,
                format!("{}:{} · {}", profile.host, profile.port, account),
            );
            ui.add_space(8.0);
            ui.colored_label(MUTED, egui::RichText::new("密码").size(12.5));
            let response = ui.add(
                egui::TextEdit::singleline(&mut app.password_input)
                    .password(true)
                    .desired_width(f32::INFINITY),
            );
            if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                connect = true;
            }
            ui.add_space(4.0);
            if let Some(p) = &mut app.password_prompt {
                ui.checkbox(&mut p.remember, "记住密码");
            }
            if let Some(hint) = &app.secret_unavailable {
                error_banner(ui, hint);
            }
            ui.add_space(8.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(egui::RichText::new("连接").color(egui::Color32::WHITE))
                            .fill(PRIMARY)
                            .stroke(egui::Stroke::NONE)
                            .corner_radius(9.0)
                            .min_size(egui::vec2(76.0, 34.0)),
                    )
                    .clicked()
                {
                    connect = true;
                }
                if ui
                    .add(egui::Button::new("取消").min_size(egui::vec2(76.0, 34.0)))
                    .clicked()
                {
                    cancel = true;
                }
            });
        });

    if cancel || !open {
        app.password_prompt = None;
        app.password_input.clear();
        return;
    }
    if connect {
        app.confirm_password(wake);
    }
}
