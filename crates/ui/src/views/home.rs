use crate::app::{App, JobKind};
use crate::theme::{self, Icon};
use eframe::egui::{self, Align, Layout, Sense, Ui, Vec2};
use okruga_core::catalog::VersionSpec;
use okruga_core::instance::InstanceKind;
use okruga_core::manifest::LoaderKind;

pub fn home(app: &mut App, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            theme::title(ui, "Главная", 29.0);
            theme::label(
                ui,
                "Версии Minecraft, загрузчики и запуск игры",
                12.0,
                theme::MUTED,
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_button(ui, "refresh-releases", Icon::Refresh, "Обновить список") && !app.busy
            {
                app.refresh_instances();
                app.load_releases(ui.ctx(), true);
            }
            if let Some(release) = &app.selected_mc {
                theme::label(ui, release, 12.0, theme::FAINT);
            }
        });
    });
    ui.add_space(12.0);
    if let Some(last) = app.last_played.clone() {
        last_played_card(app, ui, &last);
        ui.add_space(12.0);
    } else {
        ui.add_space(6.0);
    }

    if let Some(error) = &app.releases_error {
        let error = error.clone();
        theme::surface().show(ui, |ui| {
            theme::title(ui, "Не удалось получить список версий", 20.0);
            theme::label(ui, &error, 12.0, theme::RED);
            ui.add_space(6.0);
            if theme::secondary_button(ui, "Повторить", true).clicked() {
                app.load_releases(ui.ctx(), true);
            }
        });
        return;
    }

    if app.releases.is_empty() {
        ui.horizontal(|ui| {
            ui.spinner();
            theme::label(ui, "Загружаем версии Minecraft…", 12.0, theme::MUTED);
        });
        return;
    }

    let width = ui.available_width();
    let details_width = 330.0;
    let list_width = (width - details_width - 22.0).max(380.0);
    let height = ui.available_height();
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(list_width, height),
            Layout::top_down(Align::Min),
            |ui| version_list(app, ui),
        );
        ui.add_space(18.0);
        ui.allocate_ui_with_layout(
            Vec2::new(details_width, height),
            Layout::top_down(Align::Min),
            |ui| details(app, ui),
        );
    });
}

fn last_played_card(app: &mut App, ui: &mut Ui, last: &okruga_core::instance::Instance) {
    theme::surface().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                let header = match last.config.last_played_at {
                    Some(played_at) => format!(
                        "ПОСЛЕДНИЙ ЗАПУСК · {}",
                        format_ago(okruga_core::hashes::now_secs().saturating_sub(played_at))
                    ),
                    None => "ПОСЛЕДНИЙ ЗАПУСК".to_string(),
                };
                theme::label(ui, &header, 10.0, theme::FAINT);
                ui.horizontal(|ui| {
                    let name = if last.config.name.chars().count() > 36 {
                        format!("{}…", last.config.name.chars().take(35).collect::<String>())
                    } else {
                        last.config.name.clone()
                    };
                    theme::title(ui, &name, 19.0);
                    let kind = match last.config.kind {
                        InstanceKind::Main => "основной профиль",
                        InstanceKind::Personal => "личный профиль",
                        InstanceKind::Build => "сборка",
                        InstanceKind::Quick => "быстрая версия",
                        InstanceKind::Managed => "профиль",
                    };
                    theme::label(ui, kind, 10.0, theme::FAINT);
                });
                let loader = last
                    .config
                    .loader
                    .as_ref()
                    .map(|loader| format!("{} {}", loader.kind.label(), loader.version))
                    .unwrap_or_else(|| "Vanilla".to_string());
                let mods = if last.config.mods.is_empty() {
                    String::new()
                } else {
                    format!(" · {} мод(ов)", last.config.mods.len())
                };
                theme::label(
                    ui,
                    &format!("Minecraft {} · {}{}", last.config.minecraft, loader, mods),
                    11.5,
                    theme::MUTED,
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::primary_button_sized(
                    ui,
                    "Продолжить",
                    180.0,
                    !app.busy && !app.playing,
                    Some(Icon::Play),
                )
                .clicked()
                {
                    app.play_profile(ui.ctx(), last.clone());
                }
            });
        });
    });
}

fn format_ago(seconds: u64) -> String {
    if seconds < 60 {
        "только что".to_string()
    } else if seconds < 3600 {
        format!("{} мин назад", seconds / 60)
    } else if seconds < 86_400 {
        format!("{} ч назад", seconds / 3600)
    } else {
        format!("{} дн назад", seconds / 86_400)
    }
}

fn version_list(app: &mut App, ui: &mut Ui) {
    egui::Frame::new()
        .fill(theme::SURFACE)
        .stroke(egui::Stroke::new(1.0, theme::BORDER))
        .corner_radius(egui::CornerRadius::same(9))
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
                theme::icon(ui.painter(), rect, Icon::Search, theme::MUTED);
                ui.add(
                    egui::TextEdit::singleline(&mut app.search)
                        .frame(false)
                        .hint_text("Найти версию, например 1.21.4")
                        .font(theme::proportional(13.0))
                        .desired_width(f32::INFINITY),
                );
            });
        });
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        theme::label(
            ui,
            &format!("{} релизов", app.releases.len()),
            11.0,
            theme::FAINT,
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if theme::chip(ui, "Только установленные", app.installed_only, true).clicked()
            {
                app.installed_only = !app.installed_only;
            }
        });
    });
    ui.add_space(6.0);

    let query = app.search.trim().to_lowercase();
    let filtered: Vec<String> = app
        .releases
        .iter()
        .filter(|id| query.is_empty() || id.to_lowercase().contains(&query))
        .filter(|id| {
            !app.installed_only
                || [
                    None,
                    Some(LoaderKind::Fabric),
                    Some(LoaderKind::Quilt),
                    Some(LoaderKind::Forge),
                    Some(LoaderKind::NeoForge),
                    Some(LoaderKind::OptiFine),
                ]
                .iter()
                .any(|loader| app.spec_installed(&VersionSpec::new((*id).clone(), *loader)))
        })
        .cloned()
        .collect();

    egui::Frame::new()
        .fill(theme::SURFACE)
        .stroke(egui::Stroke::new(1.0, theme::BORDER))
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::same(6))
        .show(ui, |ui| {
            let height = (ui.available_height() - 6.0).max(160.0);
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .max_height(height)
                .show(ui, |ui| {
                    if filtered.is_empty() {
                        ui.add_space(24.0);
                        theme::label(ui, "Ничего не найдено", 12.0, theme::MUTED);
                        ui.add_space(24.0);
                        return;
                    }
                    for id in filtered {
                        if version_row(app, ui, &id) {
                            app.select_release(ui.ctx(), id);
                        }
                    }
                });
        });
}

fn version_row(app: &App, ui: &mut Ui, id: &str) -> bool {
    let selected = app.selected_mc.as_deref() == Some(id);
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 52.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(
        egui::Id::new(("version-hover", id)),
        response.hovered(),
        0.10,
    );
    let background = if selected {
        egui::Color32::from_rgba_unmultiplied(214, 164, 76, 20)
    } else if hover > 0.01 {
        theme::SURFACE_2
    } else {
        egui::Color32::TRANSPARENT
    };
    let painter = ui.painter();
    painter.rect_filled(rect, egui::CornerRadius::same(8), background);
    if selected {
        painter.rect_filled(
            egui::Rect::from_center_size(
                egui::Pos2::new(rect.left() + 2.0, rect.center().y),
                Vec2::new(2.0, 24.0),
            ),
            egui::CornerRadius::same(2),
            theme::ACCENT,
        );
    }
    painter.text(
        egui::Pos2::new(rect.left() + 14.0, rect.center().y - 7.0),
        egui::Align2::LEFT_CENTER,
        id,
        theme::mono(14.0),
        theme::TEXT,
    );
    painter.text(
        egui::Pos2::new(rect.left() + 14.0, rect.center().y + 11.0),
        egui::Align2::LEFT_CENTER,
        "релиз",
        theme::proportional(10.0),
        theme::MUTED,
    );

    let installed: Vec<&str> = [
        (None, "V"),
        (Some(LoaderKind::Fabric), "F"),
        (Some(LoaderKind::Quilt), "Q"),
        (Some(LoaderKind::Forge), "G"),
        (Some(LoaderKind::NeoForge), "N"),
        (Some(LoaderKind::OptiFine), "O"),
    ]
    .iter()
    .filter(|(loader, _)| app.spec_installed(&VersionSpec::new(id.to_string(), *loader)))
    .map(|(_, label)| *label)
    .collect();
    let mut x = rect.right() - 34.0;
    for tag in installed.iter().rev() {
        painter.text(
            egui::Pos2::new(x, rect.center().y),
            egui::Align2::CENTER_CENTER,
            *tag,
            theme::mono(9.5),
            theme::ACCENT,
        );
        x -= 14.0;
    }
    let chevron = egui::Rect::from_center_size(
        egui::Pos2::new(rect.right() - 16.0, rect.center().y),
        Vec2::splat(14.0),
    );
    theme::icon(
        painter,
        chevron,
        Icon::Chevron,
        if response.hovered() {
            theme::ACCENT
        } else {
            theme::FAINT
        },
    );
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.clicked()
}

fn details(app: &mut App, ui: &mut Ui) {
    let Some(minecraft) = app.selected_mc.clone() else {
        theme::surface().show(ui, |ui| {
            theme::label(ui, "Выберите версию слева", 12.0, theme::MUTED);
        });
        return;
    };
    let spec = VersionSpec::new(minecraft.clone(), app.selected_loader);
    let ready = app.spec_installed(&spec);
    let target_main = app
        .main_profile()
        .map(|instance| {
            instance.config.minecraft == minecraft
                && instance
                    .config
                    .loader
                    .as_ref()
                    .map(|loader| Some(loader.kind))
                    .unwrap_or(None)
                    == app.selected_loader
        })
        .unwrap_or(false);
    let will_create_main = app.main_profile().is_none();

    theme::surface().show(ui, |ui| {
        ui.set_width(ui.available_width());
        theme::label(ui, "ВЫБРАННАЯ ВЕРСИЯ", 10.0, theme::FAINT);
        ui.label(
            egui::RichText::new(&minecraft)
                .font(theme::display(32.0))
                .color(theme::TEXT),
        );
        theme::label(ui, "Minecraft Java Edition", 11.0, theme::MUTED);
        ui.add_space(10.0);
        theme::divider(ui);
        ui.add_space(10.0);

        theme::label(ui, "Загрузчик", 11.0, theme::MUTED);
        ui.horizontal_wrapped(|ui| {
            if theme::chip(ui, "Vanilla", app.selected_loader.is_none(), true).clicked() {
                app.selected_loader = None;
            }
            let fabric = app.loader_version(LoaderKind::Fabric).map(str::to_string);
            let quilt = app.loader_version(LoaderKind::Quilt).map(str::to_string);
            let forge = app.loader_version(LoaderKind::Forge).map(str::to_string);
            let neoforge = app.loader_version(LoaderKind::NeoForge).map(str::to_string);
            if theme::chip(
                ui,
                "Fabric",
                app.selected_loader == Some(LoaderKind::Fabric),
                fabric.is_some(),
            )
            .clicked()
            {
                app.selected_loader = Some(LoaderKind::Fabric);
            }
            if theme::chip(
                ui,
                "Quilt",
                app.selected_loader == Some(LoaderKind::Quilt),
                quilt.is_some(),
            )
            .clicked()
            {
                app.selected_loader = Some(LoaderKind::Quilt);
            }
            if theme::chip(
                ui,
                "Forge",
                app.selected_loader == Some(LoaderKind::Forge),
                forge.is_some(),
            )
            .clicked()
            {
                app.selected_loader = Some(LoaderKind::Forge);
            }
            if theme::chip(
                ui,
                "NeoForge",
                app.selected_loader == Some(LoaderKind::NeoForge),
                neoforge.is_some(),
            )
            .clicked()
            {
                app.selected_loader = Some(LoaderKind::NeoForge);
            }
        });
        if app.loader_loading && app.loader_version(LoaderKind::Fabric).is_none() {
            ui.horizontal(|ui| {
                ui.spinner();
                theme::label(ui, "Проверяем загрузчики…", 10.5, theme::FAINT);
            });
        }
        if let Some(kind) = app.selected_loader {
            if let Some(version) = app.loader_version(kind) {
                theme::label(
                    ui,
                    &format!("Версия загрузчика: {version}"),
                    10.5,
                    theme::FAINT,
                );
            }
        }

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let (dot, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
            ui.painter().circle_filled(
                dot.center(),
                3.0,
                if ready { theme::GREEN } else { theme::FAINT },
            );
            theme::label(
                ui,
                if ready {
                    "Скачана"
                } else {
                    "Не скачана"
                },
                11.0,
                theme::MUTED,
            );
            ui.add_space(6.0);
            theme::label(
                ui,
                if target_main {
                    "Основной профиль"
                } else if will_create_main {
                    "Установится в основной профиль"
                } else {
                    "Быстрый инстанс"
                },
                10.0,
                if target_main {
                    theme::GREEN
                } else {
                    theme::FAINT
                },
            );
        });
        ui.add_space(6.0);

        let label = if app.busy && app.job != JobKind::None {
            if app.job == JobKind::Play {
                "ЗАПУСК…"
            } else {
                "ЗАГРУЗКА…"
            }
        } else if ready {
            "ИГРАТЬ"
        } else {
            "СКАЧАТЬ"
        };
        let enabled = !app.busy && !app.playing;
        let icon = if ready { Icon::Play } else { Icon::Download };
        if theme::primary_button(ui, label, enabled, Some(icon)).clicked() {
            if ready {
                app.start_play(ui.ctx());
            } else {
                app.start_download(ui.ctx());
            }
        }

        if app.busy && app.job != JobKind::None {
            if let Some(progress) = &app.progress {
                let fraction = if progress.total > 0 {
                    progress.done as f32 / progress.total as f32
                } else {
                    0.0
                };
                let detail = if progress.total > 0 {
                    format!(
                        "{:>5.1}% · {:.1} / {:.1} МБ",
                        fraction * 100.0,
                        progress.done as f64 / 1048576.0,
                        progress.total as f64 / 1048576.0
                    )
                } else {
                    "подготовка".to_string()
                };
                ui.add_space(8.0);
                theme::progress(ui, fraction, &app.stage, &detail);
            }
        }

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if theme::secondary_button(ui, "Открыть версии", true).clicked() {
                App::open_path(&app.launcher.game_dir().join("versions"));
            }
            if theme::secondary_button(ui, "Открыть папку игры", true).clicked() {
                App::open_path(&app.launcher.game_dir());
            }
        });
        if let Some(main) = app.main_profile() {
            if main.config.kind == InstanceKind::Main {
                ui.add_space(4.0);
                theme::label(
                    ui,
                    &format!("Основной профиль: {}", main.dir.display()),
                    9.5,
                    theme::FAINT,
                );
            }
        }
    });
}

fn icon_button(ui: &mut Ui, id: &str, icon: Icon, tooltip: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(
        egui::Id::new(("icon-button", id)),
        response.hovered(),
        0.1,
    );
    if hover > 0.01 {
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(8), theme::SURFACE_2);
    }
    theme::icon(
        ui.painter(),
        rect.shrink(8.0),
        icon,
        if response.hovered() {
            theme::TEXT
        } else {
            theme::MUTED
        },
    );
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.on_hover_text(tooltip).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_relative_launch_time() {
        assert_eq!(format_ago(0), "только что");
        assert_eq!(format_ago(59), "только что");
        assert_eq!(format_ago(60), "1 мин назад");
        assert_eq!(format_ago(3599), "59 мин назад");
        assert_eq!(format_ago(3600), "1 ч назад");
        assert_eq!(format_ago(86_399), "23 ч назад");
        assert_eq!(format_ago(86_400), "1 дн назад");
    }
}
