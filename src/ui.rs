//! egui 管理界面：左侧连接列表、顶部标签栏、中央远程画面、底部状态栏。
//!
//! 注意：远程画面的键盘/鼠标不在这里处理——桌面区聚焦（捕获）时由
//! main.rs 在 winit 层截获原始事件直接发给会话；egui 只画画面和
//! 管理控件。

use std::sync::Arc;

use crate::app::{App, ProfileForm};

pub fn show(app: &mut App, ui: &mut egui::Ui, wake: &Arc<dyn Fn() + Send + Sync>) {
    egui::Panel::left("connections")
        .exact_size(260.0)
        .resizable(false)
        .show(ui, |ui| connection_list(app, ui));

    egui::Panel::top("tabs").show(ui, |ui| tab_bar(app, ui));

    egui::Panel::bottom("status").show(ui, |ui| status_bar(app, ui));

    egui::CentralPanel::default().show(ui, |ui| desktop(app, ui));

    profile_form_window(app, ui);
    password_window(app, ui, wake);
}

fn connection_list(app: &mut App, ui: &mut egui::Ui) {
    ui.heading("连接");
    ui.horizontal(|ui| {
        if ui.button("＋ 新增").clicked() {
            app.form = Some(ProfileForm::default());
        }
        let selected = app.selected_profile.clone();
        if ui
            .add_enabled(selected.is_some(), egui::Button::new("编辑"))
            .clicked()
            && let Some(id) = &selected
            && let Some(profile) = app.store.profiles.iter().find(|p| &p.id == id)
        {
            app.form = Some(ProfileForm::from_profile(profile));
        }
        if ui
            .add_enabled(selected.is_some(), egui::Button::new("删除"))
            .clicked()
            && let Some(id) = &selected
        {
            app.store.profiles.retain(|p| &p.id != id);
            app.selected_profile = None;
            app.save_profiles();
        }
    });
    ui.separator();

    let mut connect_id: Option<String> = None;
    egui::ScrollArea::vertical().show(ui, |ui| {
        for profile in &app.store.profiles {
            let is_selected = app.selected_profile.as_deref() == Some(profile.id.as_str());
            let label = format!("{}\n{}:{}", profile.title(), profile.host, profile.port);
            let response = ui.selectable_label(is_selected, label);
            if response.clicked() {
                app.selected_profile = Some(profile.id.clone());
            }
            if response.double_clicked() {
                connect_id = Some(profile.id.clone());
            }
        }
        if app.store.profiles.is_empty() {
            ui.label("还没有连接，点「新增」添加。");
        }
    });

    ui.separator();
    let can_connect = app.selected_profile.is_some();
    if ui
        .add_enabled(can_connect, egui::Button::new("连接"))
        .clicked()
    {
        connect_id = app.selected_profile.clone();
    }
    ui.label("双击连接也可以打开。密码每次连接时输入，不保存。");

    if let Some(id) = connect_id {
        app.password_prompt = Some(id);
        app.password_input.clear();
    }
}

fn tab_bar(app: &mut App, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        if app.tabs.is_empty() {
            ui.label("TabDesk");
            return;
        }
        let mut switch_to: Option<usize> = None;
        let mut close: Option<usize> = None;
        for (idx, session) in app.tabs.iter().enumerate() {
            let is_active = app.active_tab == Some(idx);
            let dot = if session.status().is_connected() {
                "●"
            } else {
                "○"
            };
            if ui
                .selectable_label(is_active, format!("{dot} {}", session.title))
                .on_hover_text(format!("连接配置 {}", session.profile_id))
                .clicked()
            {
                switch_to = Some(idx);
            }
            if ui.small_button("×").clicked() {
                close = Some(idx);
            }
            ui.separator();
        }
        if let Some(idx) = switch_to {
            app.switch_tab(idx);
        }
        if let Some(idx) = close {
            app.close_tab(idx);
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let has_tab = app.active_tab.is_some();
            if ui
                .add_enabled(has_tab, egui::Button::new("Ctrl+Alt+Del"))
                .clicked()
                && let Some(session) = app.active_session()
            {
                session.send_ctrl_alt_del();
            }
            if app.captured {
                ui.colored_label(
                    egui::Color32::from_rgb(0xE0, 0x7B, 0x39),
                    "已捕获键盘/鼠标，按 Esc 退出",
                );
            } else if has_tab {
                ui.label("点击画面进入捕获");
            }
        });
    });
}

fn status_bar(app: &mut App, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        match app.active_tab.and_then(|idx| app.tabs.get(idx)) {
            Some(session) => {
                ui.label(format!("{} · {}", session.title, session.status().label()));
                if let Some((w, h)) = session.desktop_size() {
                    ui.label(format!("远程桌面 {w}×{h}"));
                }
            }
            None => {
                ui.label("未打开任何桌面");
            }
        }
        if let Some(message) = &app.message {
            ui.colored_label(egui::Color32::from_rgb(0xC0, 0x39, 0x2B), message);
        }
    });
}

fn desktop(app: &mut App, ui: &mut egui::Ui) {
    let rect = ui.available_rect_before_wrap();
    app.desktop_rect = Some(rect);

    let Some(idx) = app.active_tab else {
        app.image_rect = None;
        ui.centered_and_justified(|ui| {
            ui.label("从左侧选择一个连接，点「连接」打开远程桌面。\n可以同时打开多个桌面，用顶部标签切换。");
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

    let Some((frame_w, frame_h)) = frame_size else {
        app.image_rect = None;
        let status = session.status().label();
        ui.centered_and_justified(|ui| {
            ui.label(status);
        });
        return;
    };

    // 保持宽高比，居中绘制；image_rect 供鼠标坐标换算。
    let scale = (rect.width() / frame_w as f32).min(rect.height() / frame_h as f32);
    let size = egui::vec2(frame_w as f32 * scale, frame_h as f32 * scale);
    let image_rect = egui::Rect::from_center_size(rect.center(), size);
    app.image_rect = Some(image_rect);

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, egui::Color32::from_rgb(0x1E, 0x1E, 0x1E));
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
            egui::Stroke::new(2.0, egui::Color32::from_rgb(0xE0, 0x7B, 0x39)),
            egui::StrokeKind::Inside,
        );
    }
}

fn profile_form_window(app: &mut App, ui: &mut egui::Ui) {
    let Some(form) = &mut app.form else {
        return;
    };
    let title = if form.editing_id.is_some() {
        "编辑连接"
    } else {
        "新增连接"
    };
    let mut open = true;
    let mut save = false;
    let mut cancel = false;
    egui::Window::new(title)
        .collapsible(false)
        .resizable(false)
        .open(&mut open)
        .show(ui.ctx(), |ui| {
            egui::Grid::new("profile-form")
                .num_columns(2)
                .spacing([8.0, 6.0])
                .show(ui, |ui| {
                    ui.label("名称");
                    ui.text_edit_singleline(&mut form.name);
                    ui.end_row();
                    ui.label("主机");
                    ui.text_edit_singleline(&mut form.host);
                    ui.end_row();
                    ui.label("端口");
                    ui.text_edit_singleline(&mut form.port);
                    ui.end_row();
                    ui.label("用户名");
                    ui.text_edit_singleline(&mut form.username);
                    ui.end_row();
                    ui.label("域（可空）");
                    ui.text_edit_singleline(&mut form.domain);
                    ui.end_row();
                    ui.label("桌面宽度");
                    ui.text_edit_singleline(&mut form.width);
                    ui.end_row();
                    ui.label("桌面高度");
                    ui.text_edit_singleline(&mut form.height);
                    ui.end_row();
                });
            ui.horizontal(|ui| {
                if ui.button("保存").clicked() {
                    save = true;
                }
                if ui.button("取消").clicked() {
                    cancel = true;
                }
            });
        });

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
                app.selected_profile = Some(profile.id);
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
    let Some(profile_id) = app.password_prompt.clone() else {
        return;
    };
    let Some(profile) = app
        .store
        .profiles
        .iter()
        .find(|p| p.id == profile_id)
        .cloned()
    else {
        app.password_prompt = None;
        return;
    };

    let mut open = true;
    let mut connect = false;
    let mut cancel = false;
    egui::Window::new(format!("连接 {}", profile.title()))
        .collapsible(false)
        .resizable(false)
        .open(&mut open)
        .show(ui.ctx(), |ui| {
            ui.label(format!(
                "{}:{} · 用户 {}",
                profile.host, profile.port, profile.username
            ));
            ui.label("密码（不保存）：");
            let response =
                ui.add(egui::TextEdit::singleline(&mut app.password_input).password(true));
            if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                connect = true;
            }
            ui.horizontal(|ui| {
                if ui.button("连接").clicked() {
                    connect = true;
                }
                if ui.button("取消").clicked() {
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
        let password = std::mem::take(&mut app.password_input);
        app.password_prompt = None;
        app.open_tab(&profile, &password, Arc::clone(wake));
    }
}
