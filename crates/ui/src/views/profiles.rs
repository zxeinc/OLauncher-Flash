use super::{scene, settings};
use crate::app::{App, Dialog, ModsView, ProfileForm, Tab};
use crate::theme::{self, pixel, Icon};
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
                    pixel::Art::Package
                } else {
                    pixel::Art::User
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
    ui.add_space(12.0);
    theme::title(ui, &profile.config.name, 32.0);
    theme::label(
        ui,
        &format!(
            "Minecraft {} · {}",
            profile.config.minecraft,
            loader_name(profile)
        ),
        14.0,
        theme::colors().muted,
    );
    let ready = profile.config.ready && app.base_installed(profile);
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
    ui.add_space(4.0);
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
    ui.horizontal_wrapped(|ui| {
        if App::instance_has_mods(profile)
            && ui
                .link(format!(
                    "Установленные моды ({})",
                    profile.config.mods.len()
                ))
                .clicked()
        {
            let changed = app.mods_slug.as_ref() != Some(&profile.config.slug);
            app.mods_slug = Some(profile.config.slug.clone());
            app.mods_view = ModsView::Installed;
            app.set_tab(ui.ctx(), Tab::Mods);
            if changed {
                app.reset_mods_store(ui.ctx());
            }
        }
        if ui.link("Папка игры").clicked() {
            App::open_path(&profile.dir);
        }
        if ui.link("Журнал").clicked() {
            app.profile_section = ProfileSection::Logs;
        }
    });
}

fn profile_settings(app: &mut App, ui: &mut Ui, profile: &Instance) {
    theme::label(
        ui,
        &format!(
            "Minecraft {} · {}",
            profile.config.minecraft,
            loader_name(profile)
        ),
        14.0,
        theme::colors().muted,
    );
    let can_change = !app.busy && !app.playing && !app.mods_busy;
    if let Some(source) = &profile.config.source {
        ui.add_space(8.0);
        theme::title(ui, "Источник сборки", 18.0);
        ui.label(source.label());
        if !matches!(source, BuildSource::Pasted)
            && theme::secondary_button(ui, "Обновить сборку", can_change && !app.build_busy)
                .clicked()
        {
            app.update_build(ui.ctx(), profile.clone());
        }
    }
    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        if matches!(
            profile.config.kind,
            InstanceKind::Personal | InstanceKind::Quick
        ) && theme::secondary_button(ui, "Изменить профиль", can_change).clicked()
        {
            app.dialog = Dialog::Profile(ProfileForm::edit(profile));
        }
        if theme::secondary_button(ui, "Открыть папку", true).clicked() {
            App::open_path(&profile.dir);
        }
        if profile.config.kind != InstanceKind::Main
            && ui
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
    });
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
