use crate::app::{App, AuthProvider, Dialog, SettingsTab};
use crate::theme::{self, Icon};
use eframe::egui::{self, Align, Layout, Ui, Vec2};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub fn settings(app: &mut App, ui: &mut Ui) {
    ui.vertical(|ui| {
        theme::title(ui, "Настройки", 29.0);
        theme::label(
            ui,
            match app.settings_tab {
                SettingsTab::General => "Память, размер окна и запуск игры",
                SettingsTab::Appearance => "Оформление применяется сразу",
                SettingsTab::Paths => "Расположение игры и среда Java",
                SettingsTab::Accounts => "Управление входом в игру",
                SettingsTab::Logs => "Диагностика запуска",
            },
            12.0,
            theme::colors().muted,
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
                SettingsTab::Appearance => appearance(app, ui),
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
        (SettingsTab::Appearance, Icon::Layers),
        (SettingsTab::Paths, Icon::Folder),
        (SettingsTab::Accounts, Icon::User),
        (SettingsTab::Logs, Icon::Logs),
    ] {
        if theme::nav_item(ui, tab.label(), icon, tab.label(), app.settings_tab == tab).clicked() {
            app.settings_tab = tab;
        }
    }
}

fn appearance(app: &mut App, ui: &mut Ui) {
    let active = theme::colors().id;
    let mut selected = active;
    let mut animate = app.launcher.settings.animations;
    egui::ScrollArea::vertical()
        .id_salt("appearance")
        .show(ui, |ui| {
            let width = ((ui.available_width() - 60.0) / 6.0).clamp(98.0, 144.0);
            for (dark, title) in [(false, "Светлые темы"), (true, "Тёмные темы")]
            {
                theme::title(ui, title, 16.0);
                ui.horizontal_wrapped(|ui| {
                    for palette in theme::PALETTES
                        .iter()
                        .filter(|palette| palette.dark == dark)
                    {
                        let button = egui::Button::new(
                            egui::RichText::new(palette.name)
                                .size(12.0)
                                .color(palette.text),
                        )
                        .fill(palette.bg)
                        .stroke(egui::Stroke::new(
                            if active == palette.id {
                                2.5_f32
                            } else {
                                1.0_f32
                            },
                            if active == palette.id {
                                palette.accent
                            } else {
                                palette.border
                            },
                        ));
                        let response = ui.add_sized([width, 44.0], button);
                        ui.painter().hline(
                            response.rect.shrink(10.0).x_range(),
                            response.rect.bottom() - 6.0,
                            egui::Stroke::new(3.0_f32, palette.accent),
                        );
                        if response.clicked() {
                            selected = palette.id;
                        }
                    }
                });
            }
            if ui
                .checkbox(&mut animate, "Анимация 3D-сцен в библиотеке")
                .changed()
                || selected != active
            {
                app.set_appearance(ui.ctx(), selected, animate);
            }
            super::scene::show(
                ui,
                animate && !app.busy && !app.playing && matches!(app.dialog, Dialog::None),
            );
        });
}

fn draft_game_dir(app: &App) -> PathBuf {
    let text = app.draft.game_dir.trim();
    if text.is_empty() {
        app.launcher.game_dir()
    } else {
        let path = PathBuf::from(text);
        if path.is_absolute() {
            path
        } else {
            app.launcher.paths.root.join(path)
        }
    }
}

fn general(app: &mut App, ui: &mut Ui) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            theme::surface().show(ui, |ui| {
                ui.set_width(ui.available_width());
                theme::title(ui, "Память Minecraft", 18.0);
                ui.horizontal_wrapped(|ui|{
                    for gb in [2,4,6,8,12,16]{
                        if theme::chip(ui,&format!("{gb} ГБ"),app.draft.memory_mb==gb*1024,true).clicked(){app.draft.memory_mb=gb*1024;}
                    }
                });
                ui.spacing_mut().slider_width=(ui.available_width()-128.).clamp(140.,540.);
                theme::label(
                    ui,
                    "Сколько памяти отдавать Minecraft. Для сборки с модами обычно 4–6 ГБ.",
                    11.0,
                    theme::colors().muted,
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
                ui.horizontal_wrapped(|ui|{
                    for (w,h) in [(1280,720),(1600,900),(1920,1080),(2560,1440)]{
                        if theme::chip(ui,&format!("{w} × {h}"),(app.draft.game_width,app.draft.game_height)==(w,h),true).clicked(){app.draft.game_width=w;app.draft.game_height=h;}
                    }
                });
                ui.horizontal(|ui| {
                    theme::label(ui, "Ширина", 12.0, theme::colors().muted);
                    ui.add(
                        egui::DragValue::new(&mut app.draft.game_width)
                            .range(854..=7680)
                            .speed(8.0),
                    );
                    ui.add_space(10.0);
                    theme::label(ui, "Высота", 12.0, theme::colors().muted);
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
            ui.collapsing("Источник обновлений лаунчера", |ui| {
                ui.set_width(ui.available_width());

                theme::label(
                    ui,
                    "Репозиторий GitHub для проверки новых релизов лаунчера.",
                    11.0,
                    theme::colors().muted,
                );
                ui.add(
                    egui::TextEdit::singleline(&mut app.draft.update_repo)
                        .desired_width(f32::INFINITY)
                        .hint_text("владелец/репозиторий или ссылка на GitHub"),
                );
                theme::label(
                    ui,
                    "Если версия новее текущей, в верхней панели появится ссылка «Есть обновление».",
                    10.5,
                    theme::colors().faint,
                );
            });
            save_row(app, ui);
        });
}

fn paths(app: &mut App, ui: &mut Ui) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            save_row(app, ui);
            theme::surface().show(ui, |ui| {
                ui.set_width(ui.available_width());
                theme::title(ui, "Папка данных Minecraft", 18.0);
                theme::label(
                    ui,
                    "Здесь лежат versions, libraries, assets, mods, saves, screenshots, options.txt и logs — как в %APPDATA%\\.minecraft.",
                    11.0,
                    theme::colors().muted,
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
                            app.save_settings(ui.ctx());
                        }
                    }
                    if ui.button("Проверить папку").clicked() {
                        app.test_game_dir(ui.ctx());
                    }
                    if ui.button("По умолчанию").clicked() {
                        app.draft.game_dir.clear();
                        app.save_settings(ui.ctx());
                    }
                    if let Some(appdata) = std::env::var_os("APPDATA") {
                        let vanilla = PathBuf::from(appdata).join(".minecraft");
                        if vanilla.is_dir() && ui.button("Использовать .minecraft").clicked() {
                            app.draft.game_dir = vanilla.display().to_string();
                            app.save_settings(ui.ctx());
                        }
                    }
                });
                let game = draft_game_dir(app);
                theme::label(ui, &format!("Игра: {}", game.display()), 10.0, theme::colors().faint);
                if let Some(free) = okruga_core::files::available_space(&game) {
                    let gigabytes = free as f64 / 1_073_741_824.0;
                    theme::label(
                        ui,
                        &format!("Свободно на диске: {gigabytes:.1} ГБ"),
                        10.0,
                        if free < 512 * 1024 * 1024 {
                            theme::colors().red
                        } else {
                            theme::colors().faint
                        },
                    );
                }
                theme::label(
                    ui,
                    &format!("Профили: {}", game.join("instances").display()),
                    10.0,
                    theme::colors().faint,
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if theme::secondary_button(ui, "Открыть папку игры", true).clicked() {
                        App::open_path(&game);
                    }
                    if theme::secondary_button(ui, "Открыть профили", true).clicked() {
                        App::open_path(&game.join("instances"));
                    }
                    if theme::secondary_button(ui, "Открыть версии", true).clicked() {
                        App::open_path(&game.join("versions"));
                    }
                });
                theme::label(
                    ui,
                    "Основной профиль лежит прямо в этой папке; быстрые версии и сборки — в instances/.",
                    10.0,
                    theme::colors().faint,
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
                    theme::colors().muted,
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
                        if app.save_settings(ui.ctx()) && !app.java_loading {
                            app.java = None;
                            app.discover_java(ui.ctx());
                        }
                    }
                });
                if app.java_loading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        theme::label(ui, "Ищем Java…", 10.5, theme::colors().muted);
                    });
                } else if let Some(java) = &app.java {
                    theme::label(
                        ui,
                        &format!("Найдена Java {} ({})", java.version, java.display_path()),
                        10.5,
                        theme::colors().green,
                    );
                } else {
                    theme::label(ui, "Java не найдена - будет скачан рантайм Mojang.", 10.5, theme::colors().faint);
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
                let accounts_hint = match app.account.as_ref().map(|account| account.kind) {
                    Some(okruga_core::auth::AccountKind::Microsoft) => {
                        "Выбран аккаунт Microsoft: токен обновляется автоматически перед запуском."
                    }
                    Some(okruga_core::auth::AccountKind::Ely) => {
                        "Выбран аккаунт Ely.by: токен обновляется автоматически перед запуском."
                    }
                    _ => "Сейчас используется офлайн-вход: ник и UUID генерируются локально.",
                };
                theme::label(ui, accounts_hint, 11.0, theme::colors().muted);
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if theme::secondary_button(ui, "Офлайн-профиль", true).clicked() {
                        app.offline_name.clear();
                        app.dialog = Dialog::Offline;
                    }
                    let ms = !app.draft.microsoft_client_id.trim().is_empty();
                    if theme::secondary_button(ui, "Войти Microsoft", ms).clicked() {
                        app.start_login(ui.ctx(), AuthProvider::Microsoft);
                    }
                    let ely = !app.draft.ely_client_id.trim().is_empty();
                    if theme::secondary_button(ui, "Войти Ely.by", ely).clicked() {
                        app.start_login(ui.ctx(), AuthProvider::Ely);
                    }
                });
                ui.add_space(8.0);
                theme::label(ui, "Client ID Microsoft", 10.0, theme::colors().faint);
                ui.add(
                    egui::TextEdit::singleline(&mut app.draft.microsoft_client_id)
                        .desired_width(f32::INFINITY)
                        .hint_text("UUID приложения Microsoft OAuth"),
                );
                theme::label(ui, "Client ID Ely.by", 10.0, theme::colors().faint);
                ui.add(
                    egui::TextEdit::singleline(&mut app.draft.ely_client_id)
                        .desired_width(f32::INFINITY)
                        .hint_text("client id приложения Ely.by"),
                );
                theme::label(
                    ui,
                    "Без client id кнопки входа неактивны; офлайн-вход работает всегда.",
                    10.0,
                    theme::colors().faint,
                );
                ui.add_space(8.0);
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
                                theme::colors().accent
                            } else {
                                theme::colors().text
                            }),
                        );
                        theme::label(ui, account.kind.label(), 11.0, theme::colors().muted);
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
                    app.dialog = Dialog::DeleteAccount(id);
                }
                if app.accounts.accounts().is_empty() {
                    theme::label(ui, "Пока нет аккаунтов", 11.5, theme::colors().muted);
                }
            });
            save_row(app, ui);
        });
}

fn logs(app: &mut App, ui: &mut Ui) {
    let mut path = app.log_path();
    if !path.metadata().is_ok_and(|metadata| metadata.len() > 0) {
        if let Some(instance) = &app.last_instance {
            path = instance.launcher_log_file();
        }
    }
    show_logs(app, ui, &path);
}

pub(super) fn show_logs(app: &mut App, ui: &mut Ui, path: &Path) {
    app.refresh_logs_at(path, false);
    ui.horizontal_wrapped(|ui| {
        if ui.button("Обновить").clicked() {
            app.refresh_logs_at(path, true);
        }
        ui.checkbox(&mut app.follow_logs, "Прокручивать вниз");
        if ui.button("Открыть папку").clicked() {
            if let Some(parent) = path.parent() {
                App::open_path(parent);
            }
        }
    });
    theme::label(ui, &path.display().to_string(), 10.0, theme::colors().faint);
    ui.add_space(6.0);

    let follow = app.follow_logs;
    let logs = &app.logs;
    let height = (ui.available_height() - 12.0).max(160.0);
    egui::Frame::new()
        .fill(theme::colors().surface)
        .stroke(egui::Stroke::new(1.0_f32, theme::colors().border))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            if logs.is_empty() {
                theme::label(
                    ui,
                    "Лог появится после первого запуска игры.",
                    11.0,
                    theme::colors().muted,
                );
            } else {
                egui::ScrollArea::vertical()
                    .stick_to_bottom(follow)
                    .max_height(height)
                    .auto_shrink([false, false])
                    .show_rows(ui, 14.0, logs.len(), |ui, range| {
                        for line in &logs[range] {
                            let color = if line.contains("ERROR") || line.contains("Exception") {
                                theme::colors().red
                            } else if line.contains("WARN") {
                                theme::colors().accent
                            } else {
                                theme::colors().muted
                            };
                            ui.label(
                                egui::RichText::new(line)
                                    .font(theme::mono(10.5))
                                    .color(color),
                            );
                        }
                    });
            }
        });
    ui.ctx().request_repaint_after(Duration::from_millis(1000));
}

fn save_row(app: &mut App, ui: &mut Ui) {
    ui.horizontal(|ui| {
        if theme::primary_button_sized(ui, "Сохранить", 180.0, true, Some(Icon::Check)).clicked()
        {
            app.save_settings(ui.ctx());
        }
        theme::label(
            ui,
            "Изменения вступят в силу после сохранения.",
            12.0,
            theme::colors().muted,
        );
    });
    ui.add_space(12.0);
}
