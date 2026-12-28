use super::{scene, settings};
use crate::app::{App, Dialog, ModsView, ProfileForm, Tab};
use crate::theme::{self, icons, Icon};
use eframe::egui::{self, Align, Layout, Ui};
use okruga_core::build::BuildSource;
use okruga_core::instance::{Instance, InstanceKind};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ProfileSection {
    Overview,
    Settings,
    Logs,
}

pub fn profiles(app: &mut App, ui: &mut Ui) {
    let mut selected = app.library_profile();
    let list_width = (ui.available_width() * 0.31).clamp(240.0, 332.0);
    let height = ui.available_height();

    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(list_width, height),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_width(list_width);
                library_list(app, ui, &mut selected);
            },
        );
        ui.separator();
        let width = ui.available_width();
        ui.allocate_ui_with_layout(
            egui::vec2(width, height),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_width(width);
                if let Some(profile) = &selected {
                    ui.push_id(&profile.dir, |ui| details(app, ui, profile));
                } else {
                    empty_library(app, ui);
                }
            },
        );
    });
}

fn library_list(app: &mut App, ui: &mut Ui, selected: &mut Option<Instance>) {
    theme::title(ui, "Профили", 28.0);
    ui.horizontal(|ui| {
        if theme::secondary_button(ui, "Создать", !app.busy && !app.mods_busy).clicked() {
            new_profile(app);
        }
        if theme::secondary_button(ui, "Импорт", true).clicked() {
            app.set_tab(ui.ctx(), Tab::Builds);
        }
    });
    if app.profile_instances().count() > 5 || !app.profile_search.is_empty() {
        ui.add(
            egui::TextEdit::singleline(&mut app.profile_search)
                .hint_text("Найти профиль…")
                .desired_width(ui.available_width()),
        );
    }

    let query = app.profile_search.trim().to_lowercase();
    let mut found = false;
    let mut clicked = None;
    let height = (ui.available_height() - 42.0).max(64.0);
    egui::ScrollArea::vertical()
        .id_salt("library-profiles")
        .max_height(height)
        .show(ui, |ui| {
            for profile in app.profile_instances() {
                if !query.is_empty()
                    && !profile.config.name.to_lowercase().contains(&query)
                    && !profile.config.minecraft.contains(&query)
                {
                    continue;
                }
                found = true;
                let active = selected
                    .as_ref()
                    .is_some_and(|active| active.dir == profile.dir);
                let detail = format!(
                    "{} · {}{}",
                    profile.config.minecraft,
                    loader_name(profile),
                    if profile.config.kind == InstanceKind::Build {
                        " · Сборка"
                    } else {
                        ""
                    }
                );
                let art = if profile.config.kind == InstanceKind::Build {
                    icons::Art::Package
                } else {
                    icons::Art::User
                };
                if theme::profile_row(ui, &profile.config.name, &detail, art, active).clicked() {
                    clicked = Some(profile.clone());
                }
            }
        });
    if let Some(profile) = clicked {
        app.select_library_profile(&profile);
        *selected = Some(profile);
    }
    if !found && !query.is_empty() {
        theme::label(ui, "Ничего не найдено", 13.0, theme::colors().muted);
    }
}

fn new_profile(app: &mut App) {
    let minecraft = app
        .releases
        .first()
        .cloned()
        .unwrap_or_else(|| "26.4".to_string());
    app.dialog = Dialog::Profile(ProfileForm::create(minecraft, None));
}

fn empty_library(app: &App, ui: &mut Ui) {
    scene::show(ui, animate(app));
    ui.add_space(12.0);
    theme::title(ui, "Здесь будут ваши профили", 24.0);
    theme::label(
        ui,
        "Создайте профиль Minecraft или импортируйте готовую сборку.",
        14.0,
        theme::colors().muted,
    );
}

fn details(app: &mut App, ui: &mut Ui, profile: &Instance) {
    if app.profile_section != ProfileSection::Overview {
        ui.horizontal(|ui| {
            if ui.button("Назад").clicked() {
                app.profile_section = ProfileSection::Overview;
            }
            theme::title(
                ui,
                if app.profile_section == ProfileSection::Logs {
                    "Журнал игры"
                } else {
                    "Управление"
                },
                20.0,
            );
            ui.add(egui::Label::new(&profile.config.name).truncate());
        });
        theme::divider(ui);
    }
    match app.profile_section {
        ProfileSection::Overview => {
            egui::ScrollArea::vertical()
                .id_salt("profile-overview")
                .show(ui, |ui| {
                    scene::show(ui, animate(app));
                    overview(app, ui, profile);
                });
        }

        ProfileSection::Settings => {
            egui::ScrollArea::vertical()
                .id_salt("profile-settings")
                .show(ui, |ui| {
                    profile_settings(app, ui, profile);
                });
        }
        ProfileSection::Logs => {
            let path = profile.log_file();
            let path = if path.metadata().is_ok_and(|metadata| metadata.len() > 0) {
                path
            } else {
                profile.launcher_log_file()
            };
            settings::show_logs(app, ui, &path);
        }
    }
}

fn overview(app: &mut App, ui: &mut Ui, profile: &Instance) {
    let ready = profile.config.ready && app.base_installed(profile);
    ui.add_space(6.);
    theme::surface().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            theme::title(ui, &profile.config.name, 26.);

            theme::status_dot(
                ui,
                if ready {
                    theme::colors().green
                } else {
                    theme::colors().muted
                },
                if ready {
                    "Готов к запуску"
                } else {
                    "Требуется установка"
                },
            );
        });
        ui.horizontal_wrapped(|ui| {
            theme::label(ui, &summary(profile), 14., theme::colors().muted);
            if let Some(time) = profile.config.last_played_at {
                let ago =
                    super::home::format_ago(okruga_core::hashes::now_secs().saturating_sub(time));
                theme::label(
                    ui,
                    &format!("·  Последний запуск {ago}"),
                    13.,
                    theme::colors().muted,
                );
            }
        });
        ui.add_space(4.);
        ui.horizontal_wrapped(|ui| {
            if theme::primary_button_sized(
                ui,
                if ready {
                    "Играть"
                } else {
                    "Установить и играть"
                },
                218.0,
                !app.busy && !app.playing && !app.mods_busy,
                Some(if ready { Icon::Play } else { Icon::Download }),
            )
            .clicked()
            {
                app.play_profile(ui.ctx(), profile.clone());
            }
            let manage = if profile.config.kind == InstanceKind::Build {
                "Управление сборкой"
            } else {
                "Управление профилем"
            };
            if theme::secondary_button(ui, manage, true).clicked() {
                app.profile_section = ProfileSection::Settings;
            }
        });
    });
    ui.add_space(5.);
    shortcuts(app, ui, profile);
}

fn summary(profile: &Instance) -> String {
    let mut label = format!(
        "Minecraft {}  ·  {}",
        profile.config.minecraft,
        loader_name(profile)
    );
    if let Some(loader) = profile
        .config
        .loader
        .as_ref()
        .filter(|l| !l.version.is_empty())
    {
        label.push_str(&format!(" {}", loader.version));
    }
    label
}

fn shortcut(ui: &mut Ui, icon: Icon, title: &str, hint: &str) -> bool {
    let (rect, res) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 76.), egui::Sense::click());
    res.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
    let c = theme::colors();
    let active = res.hovered() || res.has_focus();
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 11, if active { c.accent_dim } else { c.surface });
    painter.rect_stroke(
        rect,
        11,
        egui::Stroke::new(1.0_f32, if active { c.accent } else { c.border }),
        egui::StrokeKind::Inside,
    );
    theme::icon(
        &painter,
        egui::Rect::from_center_size(
            rect.left_center() + egui::vec2(24., 0.),
            egui::Vec2::splat(24.),
        ),
        icon,
        c.accent,
    );
    for (text, size, y, color) in [(title, 14., -11., c.text), (hint, 12., 11., c.muted)] {
        painter.text(
            rect.left_center() + egui::vec2(46., y),
            egui::Align2::LEFT_CENTER,
            text,
            theme::proportional(size),
            color,
        );
    }
    res.on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

fn shortcuts(app: &mut App, ui: &mut Ui, profile: &Instance) {
    let ctx = ui.ctx().clone();
    let mods = App::instance_has_mods(profile);
    ui.columns(if mods { 3 } else { 2 }, |cols| {
        if mods {
            let enabled = profile.config.mods.iter().filter(|m| m.enabled).count();
            if shortcut(
                &mut cols[2],
                Icon::Mods,
                "Моды",
                &format!("Включено {enabled} из {}", profile.config.mods.len()),
            ) {
                let changed = app.mods_slug.as_ref() != Some(&profile.config.slug);
                app.mods_slug = Some(profile.config.slug.clone());
                app.mods_view = ModsView::Installed;
                app.set_tab(&ctx, Tab::Mods);
                if changed {
                    app.reset_mods_store(&ctx);
                }
            }
        }
        if shortcut(&mut cols[0], Icon::Folder, "Папка игры", "Открыть файлы")
        {
            App::open_path(&profile.dir);
        }
        if shortcut(&mut cols[1], Icon::Logs, "Журнал", "Последний запуск") {
            app.profile_section = ProfileSection::Logs;
        }
    });
}

fn profile_settings(app: &mut App, ui: &mut Ui, profile: &Instance) {
    let can_change = !app.busy && !app.playing && !app.mods_busy && !app.build_busy;
    theme::surface().show(ui, |ui| {
        ui.set_width(ui.available_width());
        theme::title(ui, &summary(profile), 19.);
        ui.add(
            egui::Label::new(
                egui::RichText::new(profile.dir.display().to_string()).color(theme::colors().muted),
            )
            .wrap(),
        );
        ui.horizontal_wrapped(|ui| {
            if matches!(
                profile.config.kind,
                InstanceKind::Personal | InstanceKind::Quick
            ) && theme::secondary_button(ui, "Изменить профиль", can_change).clicked()
            {
                app.dialog = Dialog::Profile(ProfileForm::edit(profile));
            }
            if ui.button("Копировать путь").clicked() {
                ui.ctx().copy_text(profile.dir.display().to_string());
            }
        });
    });
    if let Some(source) = &profile.config.source {
        theme::surface().show(ui, |ui| {
            ui.set_width(ui.available_width());
            theme::title(ui, "Источник сборки", 18.);
            ui.label(source.label());
            if matches!(source, BuildSource::Pasted) {
                ui.small("Для обновления импортируйте новый JSON.");
            } else if theme::secondary_button(ui, "Обновить сборку", can_change).clicked()
            {
                app.update_build(ui.ctx(), profile.clone());
            }
        });
    }
    shortcuts(app, ui, profile);
    if profile.config.kind != InstanceKind::Main {
        ui.add_space(12.);
        theme::divider(ui);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    can_change,
                    egui::Button::new(
                        egui::RichText::new("Удалить профиль").color(theme::colors().red),
                    ),
                )
                .clicked()
            {
                app.dialog = Dialog::DeleteProfile(profile.clone());
            }
            ui.small("Перед удалением сохраните копию миров.");
        });
    }
}

fn loader_name(profile: &Instance) -> &str {
    profile
        .config
        .loader
        .as_ref()
        .map(|loader| loader.kind.label())
        .unwrap_or("Vanilla")
}

fn animate(app: &App) -> bool {
    app.launcher.settings.animations
        && !app.busy
        && !app.playing
        && !app.mods_busy
        && !app.build_busy
        && matches!(app.dialog, Dialog::None)
}
