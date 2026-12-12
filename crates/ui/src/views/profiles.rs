use crate::app::{App, Dialog, ProfileForm, Tab};
use crate::theme::{self, Icon};
use eframe::egui::{self, Align, Layout, Sense, Ui, Vec2};
use okruga_core::build::BuildSource;
use okruga_core::instance::{Instance, InstanceKind};

pub fn profiles(app: &mut App, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            theme::title(ui, "Профили", 29.0);
            theme::label(
                ui,
                "Основной профиль, личные профили и сборки (JSON или GitHub-моды)",
                12.0,
                theme::MUTED,
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .allocate_ui_with_layout(
                    Vec2::new(190.0, 48.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        theme::primary_button(ui, "Создать профиль", true, Some(Icon::Plus))
                            .clicked()
                    },
                )
                .inner
            {
                let minecraft = app
                    .selected_mc
                    .clone()
                    .or_else(|| app.releases.first().cloned())
                    .unwrap_or_else(|| "1.21.1".to_string());
                app.dialog = Dialog::Profile(ProfileForm::create(
                    minecraft,
                    app.selected_loader
                        .or(Some(okruga_core::manifest::LoaderKind::Fabric)),
                ));
            }
        });
    });
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        if theme::chip(ui, "Быстрые версии", app.show_quick, true).clicked() {
            app.show_quick = !app.show_quick;
        }
        ui.add(
            egui::TextEdit::singleline(&mut app.profile_search)
                .hint_text("Найти профиль…")
                .desired_width(240.0),
        );
        theme::label(
            ui,
            "Быстрые версии запускаются с Главной и живут отдельными папками.",
            10.5,
            theme::FAINT,
        );
    });
    ui.add_space(10.0);

    let query = app.profile_search.trim().to_lowercase();
    let profiles: Vec<_> = app
        .visible_profiles()
        .into_iter()
        .filter(|profile| {
            query.is_empty()
                || profile.config.name.to_lowercase().contains(&query)
                || profile.config.minecraft.to_lowercase().contains(&query)
                || profile.config.slug.to_lowercase().contains(&query)
                || profile
                    .config
                    .source
                    .as_ref()
                    .map(|source| source.label().to_lowercase().contains(&query))
                    .unwrap_or(false)
        })
        .collect();
    if profiles.is_empty() {
        theme::surface().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add_space(10.0);
            theme::title(
                ui,
                if query.is_empty() {
                    "Пока нет профилей"
                } else {
                    "Ничего не найдено"
                },
                20.0,
            );
            theme::label(
                ui,
                if query.is_empty() {
                    "Создайте личный профиль или установите сборку."
                } else {
                    "Измените запрос или создайте новый профиль."
                },
                12.0,
                theme::MUTED,
            );
            ui.add_space(8.0);
            if theme::secondary_button(ui, "Создать профиль", true).clicked() {
                app.dialog = Dialog::Profile(ProfileForm::create(
                    app.releases
                        .first()
                        .cloned()
                        .unwrap_or_else(|| "1.21.1".to_string()),
                    Some(okruga_core::manifest::LoaderKind::Fabric),
                ));
            }
            ui.add_space(8.0);
        });
        return;
    }

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for profile in profiles {
                profile_card(app, ui, &profile);
                ui.add_space(10.0);
            }
        });
}

fn profile_card(app: &mut App, ui: &mut Ui, profile: &Instance) {
    let kind = profile.config.kind;
    let mut loader = profile
        .config
        .loader
        .as_ref()
        .map(|loader| format!("{} {}", loader.kind.label(), loader.version))
        .unwrap_or_else(|| "Vanilla".to_string());
    if let Some(optifine) = &profile.config.optifine {
        loader.push_str(&format!(" + OptiFine {optifine}"));
    }
    let kind_label = match kind {
        InstanceKind::Main => "ОСНОВНОЙ",
        InstanceKind::Build => "СБОРКА",
        InstanceKind::Personal => "ПРОФИЛЬ",
        InstanceKind::Quick => "БЫСТРАЯ",
        InstanceKind::Managed => "СТАРАЯ",
    };
    let kind_color = match kind {
        InstanceKind::Main => theme::GREEN,
        InstanceKind::Build => theme::ACCENT,
        _ => theme::MUTED,
    };
    let ready = app.base_installed(profile);

    theme::surface().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(&profile.config.name)
                            .font(theme::display(18.0))
                            .color(theme::TEXT),
                    );
                    theme::label(ui, kind_label, 9.0, kind_color);
                });
                theme::label(
                    ui,
                    &format!(
                        "Minecraft {}  ·  {}  ·  {} мод(ов)",
                        profile.config.minecraft,
                        loader,
                        profile.config.mods.len()
                    ),
                    11.5,
                    theme::MUTED,
                );
                if let Some(source) = &profile.config.source {
                    theme::label(
                        ui,
                        &format!("Источник: {}", source.label()),
                        10.0,
                        theme::FAINT,
                    );
                    if profile.config.kind == InstanceKind::Build
                        && matches!(
                            source,
                            BuildSource::Github { .. }
                                | BuildSource::Url { .. }
                                | BuildSource::Local { .. }
                        )
                    {
                        theme::label(
                            ui,
                            "Изменения проверяются при каждом запуске",
                            9.5,
                            theme::FAINT,
                        );
                    }
                }
                theme::status_dot(
                    ui,
                    if ready { theme::GREEN } else { theme::FAINT },
                    if ready && !profile.config.ready {
                        "База установлена, моды докачаются при запуске"
                    } else if ready {
                        "Готова к запуску"
                    } else {
                        "Будет установлена при первом запуске"
                    },
                );
                if profile.config.last_played_at.is_some() {
                    theme::label(ui, "Уже запускался", 9.5, theme::FAINT);
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if ready {
                    "Играть"
                } else {
                    "Установить"
                };
                if theme::primary_button_sized(
                    ui,
                    label,
                    132.0,
                    !app.busy && !app.playing,
                    Some(if ready { Icon::Play } else { Icon::Download }),
                )
                .clicked()
                {
                    app.play_profile(ui.ctx(), profile.clone());
                }
                if kind != InstanceKind::Main
                    && !app.busy
                    && !app.playing
                    && icon_button(ui, &profile.config.slug, Icon::Trash, "Удалить профиль")
                {
                    app.dialog = Dialog::DeleteProfile(profile.clone());
                }
                if (kind == InstanceKind::Personal || kind == InstanceKind::Quick)
                    && icon_button(ui, &profile.config.slug, Icon::Sliders, "Настроить")
                {
                    app.dialog = Dialog::Profile(ProfileForm::edit(profile));
                }
                if profile.config.loader.is_some()
                    && icon_button(ui, &profile.config.slug, Icon::Mods, "Моды профиля")
                {
                    app.mods_slug = Some(profile.config.slug.clone());
                    app.set_tab(ui.ctx(), Tab::Mods);
                }
                if kind == InstanceKind::Build
                    && profile
                        .config
                        .source
                        .as_ref()
                        .map(|source| !matches!(source, BuildSource::Pasted))
                        .unwrap_or(false)
                    && icon_button(ui, &profile.config.slug, Icon::Refresh, "Обновить сборку")
                {
                    app.update_build(ui.ctx(), profile.clone());
                }
                if icon_button(ui, &profile.config.slug, Icon::Folder, "Открыть папку")
                {
                    App::open_path(&profile.dir);
                }
            });
        });
    });
}

fn icon_button(ui: &mut Ui, id: &str, icon: Icon, tooltip: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(
        egui::Id::new(("profile-icon", id, tooltip)),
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
