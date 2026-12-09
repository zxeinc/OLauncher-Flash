use crate::app::{App, Dialog, SettingsTab};
use crate::theme::{self, Icon};
use eframe::egui::{self, Align, Layout, Ui, Vec2};
use std::time::Duration;

pub fn settings(app: &mut App, ui: &mut Ui) {
    ui.vertical(|ui| {
        theme::title(ui, "Настройки", 29.0);
        theme::label(
            ui,
            "Пути, память, Java, аккаунты и логи",
            12.0,
            theme::MUTED,
        );
    });
    ui.add_space(18.0);

    let height = ui.available_height();
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(188.0, height),
            Layout::top_down(Align::Min),
            |ui| subnav(app, ui),
        );
        ui.add_space(20.0);
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), height),
            Layout::top_down(Align::Min),
            |ui| match app.settings_tab {
                SettingsTab::General => general(app, ui),
                SettingsTab::Paths => paths(app, ui),
                SettingsTab::Accounts => accounts(app, ui),
                SettingsTab::Logs => logs(app, ui),
            },
        );
    });
}

fn subnav(app: &mut App, ui: &mut Ui) {
    for (tab, icon) in [
        (SettingsTab::General, Icon::Sliders),
        (SettingsTab::Paths, Icon::Folder),
        (SettingsTab::Accounts, Icon::User),
        (SettingsTab::Logs, Icon::Logs),
    ] {
        if theme::nav_item(ui, tab.label(), icon, tab.label(), app.settings_tab == tab).clicked() {
            app.settings_tab = tab;
            if tab == SettingsTab::Logs {
                app.refresh_logs(true);
            }
        }
    }
    ui.add_space(14.0);
    theme::divider(ui);
    ui.add_space(12.0);
    theme::label(ui, "ПАПКА ИГРЫ", 9.5, theme::FAINT);
    theme::label(
        ui,
        &app.launcher.game_dir().display().to_string(),
        9.5,
        theme::MUTED,
    );
}

fn general(app: &mut App, ui: &mut Ui) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            theme::surface().show(ui, |ui| {
                ui.set_width(ui.available_width());
                theme::title(ui, "Производительность", 18.0);
                theme::label(
                    ui,
                    "Сколько памяти отдавать Minecraft. Для сборки с модами обычно 4–6 ГБ.",
                    11.0,
                    theme::MUTED,
                );
                ui.add(
                    egui::Slider::new(&mut app.draft.memory_mb, 512..=16384)
                        .suffix(" МБ")
                        .logarithmic(true),
                );
            });
            ui.add_space(12.0);
            theme::surface().show(ui, |ui| {
                ui.set_width(ui.available_width());
                theme::title(ui, "Окно игры", 18.0);
                ui.horizontal(|ui| {
                    theme::label(ui, "Ширина", 12.0, theme::MUTED);
                    ui.add(
                        egui::DragValue::new(&mut app.draft.game_width)
                            .range(854..=7680)
                            .speed(8.0),
                    );
                    ui.add_space(10.0);
                    theme::label(ui, "Высота", 12.0, theme::MUTED);
                    ui.add(
                        egui::DragValue::new(&mut app.draft.game_height)
                            .range(480..=4320)
                            .speed(8.0),
                    );
                });
                ui.add_space(4.0);
                ui.checkbox(
                    &mut app.draft.close_on_launch,
                    "Закрывать лаунчер после запуска игры",
                );
            });
            ui.add_space(12.0);
            theme::surface().show(ui, |ui| {
                ui.set_width(ui.available_width());
                theme::title(ui, "Обновления", 18.0);
                theme::label(
                    ui,
                    "Репозиторий GitHub для проверки новых релизов лаунчера.",
                    11.0,
                    theme::MUTED,
                );
                ui.add(
                    egui::TextEdit::singleline(&mut app.draft.update_repo)
                        .desired_width(f32::INFINITY)
                        .hint_text("владелец/репозиторий, например okruga/launcher"),
                );
                theme::label(
                    ui,
                    "Если версия новее текущей, в сайдбаре появится ссылка на релиз.",
                    10.5,
                    theme::FAINT,
                );
            });
            save_row(app, ui);
        });
}

fn paths(app: &mut App, ui: &mut Ui) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            theme::surface().show(ui, |ui| {
                ui.set_width(ui.available_width());
                theme::title(ui, "Папка игры", 18.0);
                theme::label(
                    ui,
                    "Сюда скачиваются версии, библиотеки и ассеты. Миры и моды — в папках профилей.",
                    11.0,
                    theme::MUTED,
                );
                ui.add(
                    egui::TextEdit::singleline(&mut app.draft.game_dir)
                        .desired_width(f32::INFINITY)
                        .hint_text("по умолчанию: <корень>/game"),
                );
                ui.horizontal(|ui| {
                    if ui.button("Выбрать папку…").clicked() {
                        let mut dialog = rfd::FileDialog::new();
                        if !app.draft.game_dir.trim().is_empty() {
                            dialog = dialog.set_directory(&app.draft.game_dir);
                        }
                        if let Some(path) = dialog.pick_folder() {
                            app.draft.game_dir = path.display().to_string();
                        }
                    }
                    if ui.button("По умолчанию").clicked() {
                        app.draft.game_dir.clear();
                    }
                    if ui.button("Открыть папку версий").clicked() {
                        App::open_path(&app.launcher.game_dir().join("versions"));
                    }
                });
                ui.add_space(4.0);
                theme::label(
                    ui,
                    &format!(
                        "Версии: {}",
                        app.launcher.game_dir().join("versions").display()
                    ),
                    10.5,
                    theme::FAINT,
                );
            });

            ui.add_space(12.0);
            theme::surface().show(ui, |ui| {
                ui.set_width(ui.available_width());
                theme::title(ui, "Java", 18.0);
                theme::label(
                    ui,
                    "Пусто — лаунчер найдёт установленную Java или скачает рантайм Mojang.",
                    11.0,
                    theme::MUTED,
                );
                ui.add(
                    egui::TextEdit::singleline(&mut app.draft.java_path)
                        .desired_width(f32::INFINITY)
                        .hint_text("C:\\Program Files\\Java\\…\\bin\\java.exe"),
                );
                ui.horizontal(|ui| {
                    if ui.button("Выбрать java.exe…").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("java.exe", &["exe"])
                            .pick_file()
                        {
                            app.draft.java_path = path.display().to_string();
                        }
                    }
                    if ui.button("Найти автоматически").clicked() {
                        app.draft.java_path.clear();
                    }
                });
                if let Some(java) = &app.java {
                    theme::label(
                        ui,
                        &format!("Найдена Java {} ({})", java.version, java.display_path()),
                        10.5,
                        theme::GREEN,
                    );
                }
            });
            save_row(app, ui);
        });
}

fn accounts(app: &mut App, ui: &mut Ui) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            theme::surface().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    theme::title(ui, "Аккаунты", 18.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::secondary_button(ui, "Офлайн-профиль", true).clicked()
                        {
                            app.offline_name.clear();
                            app.dialog = Dialog::Offline;
                        }
                    });
                });
                theme::label(
                    ui,
                    "Пока используется офлайн-вход: ник и UUID генерируются локально.",
                    11.0,
                    theme::MUTED,
                );
                ui.add_space(6.0);
                let mut select = None;
                let mut remove = None;
                for account in app.accounts.accounts() {
                    ui.horizontal(|ui| {
                        let selected = app
                            .account
                            .as_ref()
                            .map(|current| current.id == account.id)
                            .unwrap_or(false);
                        ui.label(
                            egui::RichText::new(if selected {
                                format!("● {}", account.name)
                            } else {
                                format!("○ {}", account.name)
                            })
                            .font(theme::proportional(13.0))
                            .color(if selected {
                                theme::ACCENT
                            } else {
                                theme::TEXT
                            }),
                        );
                        theme::label(ui, account.kind.label(), 11.0, theme::MUTED);
                        if ui.small_button("Выбрать").clicked() {
                            select = Some(account.id.clone());
                        }
                        if ui.small_button("Удалить").clicked() {
                            remove = Some(account.id.clone());
                        }
                    });
                }
                if let Some(id) = select {
                    app.select_account(&id);
                }
                if let Some(id) = remove {
                    app.remove_account(&id);
                }
                if app.accounts.accounts().is_empty() {
                    theme::label(ui, "Пока нет аккаунтов", 11.5, theme::MUTED);
                }
            });
        });
}

fn logs(app: &mut App, ui: &mut Ui) {
    app.refresh_logs(false);
    ui.horizontal(|ui| {
        theme::title(ui, "Логи игры", 18.0);
        if ui.button("Обновить").clicked() {
            app.refresh_logs(true);
        }
        ui.checkbox(&mut app.follow_logs, "Прокручивать вниз");
        if ui.button("Открыть папку").clicked() {
            if let Some(parent) = app.log_path().parent() {
                App::open_path(parent);
            }
        }
    });
    theme::label(
        ui,
        &app.log_path().display().to_string(),
        10.0,
        theme::FAINT,
    );
    ui.add_space(6.0);

    let follow = app.follow_logs;
    let logs = &app.logs;
    let height = (ui.available_height() - 12.0).max(160.0);
    egui::Frame::new()
        .fill(egui::Color32::from_rgb(7, 13, 15))
        .stroke(egui::Stroke::new(1.0, theme::BORDER))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .stick_to_bottom(follow)
                .max_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if logs.is_empty() {
                        theme::label(
                            ui,
                            "Лог появится после первого запуска игры.",
                            11.0,
                            theme::MUTED,
                        );
                    }
                    for line in logs {
                        let color = if line.contains("ERROR") || line.contains("Exception") {
                            theme::RED
                        } else if line.contains("WARN") {
                            theme::ACCENT
                        } else {
                            theme::MUTED
                        };
                        ui.label(
                            egui::RichText::new(line)
                                .font(theme::mono(10.5))
                                .color(color),
                        );
                    }
                });
        });
    ui.ctx().request_repaint_after(Duration::from_millis(1000));
}

fn save_row(app: &mut App, ui: &mut Ui) {
    ui.add_space(14.0);
    let clicked = ui
        .allocate_ui_with_layout(
            Vec2::new(210.0, 48.0),
            Layout::left_to_right(Align::Center),
            |ui| theme::primary_button(ui, "Сохранить", true, Some(Icon::Check)).clicked(),
        )
        .inner;
    if clicked {
        app.save_settings(ui.ctx());
    }
}
