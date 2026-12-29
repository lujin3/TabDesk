//! egui 管理界面：顶部标签栏 + 连接卡片页 / 中央远程画面。
//!
//! 交互（mockup v3）：没有左侧连接列表和底部状态栏。顶部只有桌面
//! tab 和一个 ＋；点 ＋ 打开「新连接」卡片页，点卡片直接连接；
//! 切到远程桌面 tab 时画面占满中央区。全屏时顶栏隐藏，鼠标移到
//! 窗口顶部唤出浮层顶栏（不改变画面区尺寸）。
//!
//! 注意：远程画面的键盘/鼠标不在这里处理——桌面区捕获时由 main.rs
//! 在 winit 层截获原始事件直接发给会话；egui 只画画面和管理控件。
//! 捕获时 egui 收不到 pointer 位置，全屏唤出靠 main.rs 写入的
//! `app.pointer_pos`。

use std::sync::Arc;

use crate::app::{App, ProfileForm};

// 深色主题配色（mockup v3）。
const BG: egui::Color32 = egui::Color32::from_rgb(0x11, 0x15, 0x1d);
const PANEL: egui::Color32 = egui::Color32::from_rgb(0x16, 0x1c, 0x27);
const CARD: egui::Color32 = egui::Color32::from_rgb(0x1a, 0x22, 0x31);
const CARD_HOVER: egui::Color32 = egui::Color32::from_rgb(0x1e, 0x28, 0x3d);
const BORDER: egui::Color32 = egui::Color32::from_rgb(0x27, 0x32, 0x48);
const PRIMARY: egui::Color32 = egui::Color32::from_rgb(0x2f, 0x6b, 0xff);
const TEXT: egui::Color32 = egui::Color32::from_rgb(0xe6, 0xea, 0xf2);
const MUTED: egui::Color32 = egui::Color32::from_rgb(0x8b, 0x96, 0xa8);
const FAINT: egui::Color32 = egui::Color32::from_rgb(0x5f, 0x6b, 0x80);
const GREEN: egui::Color32 = egui::Color32::from_rgb(0x34, 0xd3, 0x99);
const RED: egui::Color32 = egui::Color32::from_rgb(0xf8, 0x71, 0x71);
const TAB_BG: egui::Color32 = egui::Color32::from_rgb(0x1d, 0x25, 0x34);
const TAB_ACTIVE: egui::Color32 = egui::Color32::from_rgb(0x24, 0x31, 0x4a);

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
    let reveal_top = pointer_y.is_some_and(|y| y < 56.0);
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
                        .inner_margin(egui::Margin::symmetric(12, 8))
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
                    .inner_margin(egui::Margin::symmetric(12, 8)),
            )
            .show(ui, |ui| tab_bar(app, ui, wake));
    }

    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(BG))
        .show(ui, |ui| {
            if app.show_home {
                home(app, ui, wake);
            } else {
                desktop(app, ui);
            }
        });

    profile_form_window(app, ui);
    password_window(app, ui, wake);
}

/// 深色主题：每帧幂等设置 Style/Visuals（不重建字体）。
fn apply_theme(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.global_style_mut(|style| {
        let v = &mut style.visuals;
        v.dark_mode = true;
        v.override_text_color = Some(TEXT);
        v.weak_text_color = Some(MUTED);
        v.panel_fill = PANEL;
        v.window_fill = egui::Color32::from_rgb(0x17, 0x1e, 0x2b);
        v.window_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(0x2a, 0x34, 0x46));
        v.window_corner_radius = egui::CornerRadius::same(14);
        v.menu_corner_radius = egui::CornerRadius::same(10);
        v.extreme_bg_color = egui::Color32::from_rgb(0x10, 0x15, 0x1f);
        v.faint_bg_color = CARD;
        v.hyperlink_color = PRIMARY;
        v.error_fg_color = RED;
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
        v.widgets.hovered.bg_fill = egui::Color32::from_rgb(0x23, 0x2e, 0x44);
        v.widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(0x23, 0x2e, 0x44);
        v.widgets.hovered.bg_stroke =
            egui::Stroke::new(1.0, egui::Color32::from_rgb(0x35, 0x50, 0x7e));
        v.widgets.active.bg_fill = TAB_ACTIVE;
        v.widgets.active.weak_bg_fill = TAB_ACTIVE;

        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 7.0);
        style.spacing.window_margin = egui::Margin::same(20);
        use egui::{FontFamily::Proportional, FontId, TextStyle};
        style
            .text_styles
            .insert(TextStyle::Body, FontId::new(14.5, Proportional));
        style
            .text_styles
            .insert(TextStyle::Button, FontId::new(14.0, Proportional));
        style
            .text_styles
            .insert(TextStyle::Heading, FontId::new(20.0, Proportional));
        style
            .text_styles
            .insert(TextStyle::Small, FontId::new(12.0, Proportional));
    });
}

fn tab_bar(app: &mut App, ui: &mut egui::Ui, wake: &Arc<dyn Fn() + Send + Sync>) {
    ui.horizontal(|ui| {
        // Logo 块。
        let (logo_rect, _) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::hover());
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
            let galley = ui
                .painter()
                .layout_no_wrap(session.title.clone(), font, text_color);
            let tab_size = egui::vec2(galley.size().x + 38.0, 32.0);
            let (tab_rect, tab_response) = ui.allocate_exact_size(tab_size, egui::Sense::click());
            let painter = ui.painter_at(tab_rect);
            painter.rect_filled(tab_rect, 9.0, if is_active { TAB_ACTIVE } else { TAB_BG });
            if is_active {
                painter.rect_stroke(
                    tab_rect,
                    9.0,
                    egui::Stroke::new(1.0, egui::Color32::from_rgb(0x35, 0x50, 0x7e)),
                    egui::StrokeKind::Inside,
                );
            }
            painter.circle_filled(
                egui::pos2(tab_rect.min.x + 14.0, tab_rect.center().y),
                4.0,
                dot_color,
            );
            painter.galley(
                egui::pos2(
                    tab_rect.min.x + 24.0,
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
            if ui
                .add(
                    egui::Button::new(egui::RichText::new("×").color(MUTED))
                        .fill(egui::Color32::TRANSPARENT)
                        .stroke(egui::Stroke::NONE)
                        .corner_radius(7.0),
                )
                .on_hover_text("关闭标签")
                .clicked()
            {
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
            let _ = ui.add(
                egui::Button::new(egui::RichText::new("新连接").color(TEXT))
                    .fill(TAB_ACTIVE)
                    .stroke(egui::Stroke::new(
                        1.0,
                        egui::Color32::from_rgb(0x35, 0x50, 0x7e),
                    ))
                    .corner_radius(9.0),
            );
            if !app.tabs.is_empty()
                && ui
                    .add(
                        egui::Button::new(egui::RichText::new("×").color(MUTED))
                            .fill(egui::Color32::TRANSPARENT)
                            .stroke(egui::Stroke::NONE)
                            .corner_radius(7.0),
                    )
                    .on_hover_text("回到当前桌面")
                    .clicked()
            {
                app.show_home = false;
            }
        }

        // ＋ 打开新连接页。
        if ui
            .add(
                egui::Button::new(
                    egui::RichText::new("＋")
                        .color(egui::Color32::WHITE)
                        .size(16.0),
                )
                .fill(PRIMARY)
                .stroke(egui::Stroke::NONE)
                .corner_radius(9.0)
                .min_size(egui::vec2(32.0, 32.0)),
            )
            .on_hover_text("新连接")
            .clicked()
        {
            app.show_home = true;
        }

        // 右侧工具按钮只在远程桌面页显示。
        if !app.show_home {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let has_tab = app.active_tab.is_some();
                let is_terminal = app
                    .active_tab
                    .and_then(|idx| app.tabs.get(idx))
                    .is_some_and(|s| s.status().is_terminal());

                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(if app.fullscreen {
                                "退出全屏"
                            } else {
                                "全屏"
                            })
                            .color(egui::Color32::WHITE),
                        )
                        .fill(PRIMARY)
                        .stroke(egui::Stroke::NONE)
                        .corner_radius(9.0),
                    )
                    .on_hover_text("Ctrl+Alt+Enter")
                    .clicked()
                {
                    app.request_toggle_fullscreen();
                }
                if is_terminal {
                    if ui.button("重连").clicked()
                        && let Some(idx) = app.active_tab
                    {
                        app.request_reconnect(idx, wake);
                    }
                } else if ui.add_enabled(has_tab, egui::Button::new("断开")).clicked() {
                    app.disconnect_active();
                }
                if ui
                    .add_enabled(has_tab, egui::Button::new("Ctrl+Alt+Del"))
                    .clicked()
                    && let Some(session) = app.active_session()
                {
                    session.send_ctrl_alt_del();
                }
            });
        }
    });
}

/// 连接卡片页（点 ＋ 打开）。
fn home(app: &mut App, ui: &mut egui::Ui, wake: &Arc<dyn Fn() + Send + Sync>) {
    // 连接页不参与桌面捕获判断。
    app.desktop_rect = None;
    app.image_rect = None;

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(26.0);
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.vertical(|ui| {
                    ui.heading("连接");
                    ui.colored_label(MUTED, "点击卡片打开远程桌面");
                    if let Some(hint) = &app.secret_unavailable {
                        ui.add_space(6.0);
                        ui.colored_label(RED, hint);
                    }
                    if let Some(message) = &app.message {
                        ui.add_space(6.0);
                        ui.colored_label(RED, message);
                    }
                    ui.add_space(16.0);
                    card_grid(app, ui, wake);
                });
            });
            ui.add_space(30.0);
        });
}

enum CardAction {
    Open(String),
    Switch(usize),
    Edit(String),
    Delete(String),
    New,
}

fn card_grid(app: &mut App, ui: &mut egui::Ui, wake: &Arc<dyn Fn() + Send + Sync>) {
    const CARD_W: f32 = 230.0;
    const CARD_H: f32 = 158.0;
    const GAP: f32 = 14.0;

    let avail = (ui.available_width() - 30.0).max(CARD_W);
    let cols = (((avail + GAP) / (CARD_W + GAP)).floor() as usize).max(1);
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
        ui.add_space(GAP - 8.0);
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
    painter.rect_stroke(
        rect,
        14.0,
        egui::Stroke::new(1.0, BORDER),
        egui::StrokeKind::Inside,
    );

    // 头像块：名称首字 + 按 id 哈希选色。
    let avatar =
        egui::Rect::from_min_size(rect.min + egui::vec2(16.0, 16.0), egui::vec2(38.0, 38.0));
    let hash = profile.id.bytes().fold(0usize, |acc, b| {
        acc.wrapping_mul(31).wrapping_add(b as usize)
    });
    painter.rect_filled(avatar, 11.0, AVATAR_COLORS[hash % AVATAR_COLORS.len()]);
    let initial = profile.title().chars().next().unwrap_or('?').to_string();
    painter.text(
        avatar.center(),
        egui::Align2::CENTER_CENTER,
        initial,
        egui::FontId::proportional(17.0),
        egui::Color32::WHITE,
    );

    // 名称 + 状态点。
    let name_pos = rect.min + egui::vec2(16.0, 66.0);
    painter.circle_filled(
        name_pos + egui::vec2(4.0, 8.0),
        4.0,
        if connected { GREEN } else { FAINT },
    );
    painter.text(
        name_pos + egui::vec2(16.0, 0.0),
        egui::Align2::LEFT_TOP,
        truncate(profile.title(), 14),
        egui::FontId::proportional(15.0),
        TEXT,
    );
    painter.text(
        rect.min + egui::vec2(16.0, 92.0),
        egui::Align2::LEFT_TOP,
        format!("{}:{}", profile.host, profile.port),
        egui::FontId::proportional(12.5),
        MUTED,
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
    if !meta.is_empty() {
        painter.text(
            rect.min + egui::vec2(16.0, 112.0),
            egui::Align2::LEFT_TOP,
            truncate(&meta, 24),
            egui::FontId::proportional(12.5),
            FAINT,
        );
    }
    if open_tab.is_some() {
        let badge =
            egui::Rect::from_min_size(rect.min + egui::vec2(16.0, 132.0), egui::vec2(118.0, 20.0));
        painter.rect_filled(badge, 10.0, egui::Color32::from_rgb(0x12, 0x35, 0x28));
        painter.text(
            badge.center(),
            egui::Align2::CENTER_CENTER,
            "已打开 · 点击切换",
            egui::FontId::proportional(11.5),
            GREEN,
        );
    }

    // 右上角编辑/删除小按钮（后注册，盖在卡片点击之上）。
    let mut action = None;
    let edit_rect = egui::Rect::from_min_size(
        rect.max - egui::vec2(62.0, size.y - 12.0),
        egui::vec2(26.0, 26.0),
    );
    let delete_rect = egui::Rect::from_min_size(
        rect.max - egui::vec2(32.0, size.y - 12.0),
        egui::vec2(26.0, 26.0),
    );
    if ui
        .put(
            edit_rect,
            egui::Button::new(egui::RichText::new("✎").color(MUTED).size(12.0))
                .fill(TAB_BG)
                .stroke(egui::Stroke::NONE)
                .corner_radius(8.0),
        )
        .on_hover_text("编辑")
        .clicked()
    {
        action = Some(CardAction::Edit(profile.id.clone()));
    }
    if ui
        .put(
            delete_rect,
            egui::Button::new(egui::RichText::new("×").color(MUTED).size(14.0))
                .fill(TAB_BG)
                .stroke(egui::Stroke::NONE)
                .corner_radius(8.0),
        )
        .on_hover_text("删除")
        .clicked()
    {
        action = Some(CardAction::Delete(profile.id.clone()));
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
    let fill = if response.hovered() { CARD_HOVER } else { BG };
    painter.rect_filled(rect, 14.0, fill);
    // 虚线边框：egui 无现成虚线矩形，用小段线模拟四边。
    let stroke = egui::Stroke::new(1.0, BORDER);
    let dash = |from: egui::Pos2, to: egui::Pos2| {
        let len = from.distance(to);
        let dir = (to - from) / len.max(1.0);
        let mut t = 0.0;
        while t < len {
            let end = (t + 6.0).min(len);
            painter.line_segment([from + dir * t, from + dir * end], stroke);
            t += 11.0;
        }
    };
    dash(rect.left_top(), rect.right_top());
    dash(rect.right_top(), rect.right_bottom());
    dash(rect.right_bottom(), rect.left_bottom());
    dash(rect.left_bottom(), rect.left_top());
    painter.text(
        rect.center() - egui::vec2(0.0, 16.0),
        egui::Align2::CENTER_CENTER,
        "＋",
        egui::FontId::proportional(26.0),
        FAINT,
    );
    painter.text(
        rect.center() + egui::vec2(0.0, 18.0),
        egui::Align2::CENTER_CENTER,
        "新增连接",
        egui::FontId::proportional(14.0),
        MUTED,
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

fn desktop(app: &mut App, ui: &mut egui::Ui) {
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
    painter.rect_filled(rect, 0.0, BG);

    let Some((frame_w, frame_h)) = frame_size else {
        app.image_rect = None;
        let status = session.status().label();
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            status,
            egui::FontId::proportional(16.0),
            MUTED,
        );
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
    if app.captured {
        painter.rect_stroke(
            image_rect,
            0.0,
            egui::Stroke::new(2.0, PRIMARY),
            egui::StrokeKind::Inside,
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
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            format!("{}\n点顶部「重连」重新连接", status.label()),
            egui::FontId::proportional(18.0),
            TEXT,
        );
        return;
    }
    // 捕获提示浮层 pill（不占顶栏）。
    let (hint, hint_color) = if app.captured {
        ("已捕获键盘鼠标 · Esc 退出", TEXT)
    } else {
        ("点击画面进入捕获", MUTED)
    };
    let font = egui::FontId::proportional(12.5);
    let galley = painter.layout_no_wrap(hint.to_owned(), font.clone(), hint_color);
    let pill = egui::Rect::from_center_size(
        egui::pos2(rect.center().x, rect.min.y + 26.0),
        galley.size() + egui::vec2(28.0, 12.0),
    );
    painter.rect_filled(
        pill,
        pill.height() / 2.0,
        egui::Color32::from_rgba_unmultiplied(0x0a, 0x0e, 0x16, 0xd8),
    );
    painter.rect_stroke(
        pill,
        pill.height() / 2.0,
        egui::Stroke::new(1.0, egui::Color32::from_rgb(0x35, 0x50, 0x7e)),
        egui::StrokeKind::Inside,
    );
    painter.galley(pill.center() - galley.size() / 2.0, galley, hint_color);
}

fn field(ui: &mut egui::Ui, label: &str, value: &mut String) {
    ui.colored_label(MUTED, egui::RichText::new(label).size(12.5));
    ui.add(egui::TextEdit::singleline(value).desired_width(f32::INFINITY));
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
                ui.vertical(|ui| {
                    ui.set_width(200.0);
                    field(ui, "用户名", &mut form.username);
                });
                ui.vertical(|ui| {
                    ui.set_width(120.0);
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
                ui.colored_label(RED, message);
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
                ui.checkbox(&mut p.remember, "记住密码（存系统钥匙串）");
            }
            if let Some(hint) = &app.secret_unavailable {
                ui.colored_label(RED, hint);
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
