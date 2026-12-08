use crate::app::{App, Dialog, ProfileForm};
use crate::theme::{self, Icon};
use eframe::egui::{self, Align, Layout, Sense, Ui, Vec2};
use okruga_core::instance::{Instance, InstanceKind};
use okruga_core::pipeline::{PackStatus, DEFAULT_SERVER};

pub fn profiles(app: &mut App, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            theme::title(ui, "Профили", 29.0);
            theme::label(
                ui,
                "Сборка «Округа» и личные профили с загрузчиками и модами",
                12.0,
                theme::MUTED,
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let clicked = ui
                .allocate_ui_with_layout(
                    Vec2::new(190.0, 48.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        theme::primary_button(ui, "Создать профиль", true, Some(Icon::Plus))
                            .clicked()
                    },
                )
                .inner;
            if clicked {
                let minecraft = app
                    .selected_mc
                    .clone()
                    .or_else(|| app.releases.first().cloned())
                    .unwrap_or_else(|| "26.3".to_string());
                app.dialog = Dialog::Profile(ProfileForm::create(
                    minecraft,
                    app.selected_loader,
                    DEFAULT_SERVER.to_string(),
                ));
            }
        });
    });
    ui.add_space(18.0);

    if app.profiles.is_empty() {
        theme::surface().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add_space(10.0);
            theme::title(ui, "Пока нет профилей", 20.0);
            theme::label(
                ui,
                "Создайте личный профиль или установите сборку «Округа» на главной.",
                12.0,
                theme::MUTED,
            );
            ui.add_space(8.0);
        });
        return;
    }

    let profiles = app.profiles.clone();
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
    let managed = profile.config.kind == InstanceKind::Managed;
    let loader = profile
        .config
        .loader
        .as_ref()
        .map(|loader| {
            format!(
                "{} {}",
                match loader.kind {
                    okruga_core::manifest::LoaderKind::Fabric => "Fabric",
                    okruga_core::manifest::LoaderKind::Quilt => "Quilt",
                    okruga_core::manifest::LoaderKind::Forge => "Forge",
                    okruga_core::manifest::LoaderKind::NeoForge => "NeoForge",
                },
                loader.version
            )
        })
        .unwrap_or_else(|| "Vanilla".to_string());
    let auto = profile.config.auto_connect || managed;
    let server = profile
        .config
        .server
        .clone()
        .or_else(|| {
            managed
                .then(|| {
                    app.pack
                        .as_ref()
                        .map(|pack| pack.server_address(DEFAULT_SERVER).to_string())
                })
                .flatten()
        })
        .unwrap_or_default();
    let mods = if managed {
        app.pack
            .as_ref()
            .map(|pack| pack.mods.len())
            .unwrap_or(profile.config.mods.len())
    } else {
        profile.config.mods.len()
    };
    let ready = profile.config.ready || (managed && matches!(app.status, PackStatus::Current));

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
                    if managed {
                        theme::label(ui, "СЕРВЕР", 9.0, theme::ACCENT);
                    }
                });
                theme::label(
                    ui,
                    &format!(
                        "Minecraft {}  ·  {}  ·  {} мод(ов)",
                        profile.config.minecraft, loader, mods
                    ),
                    11.5,
                    theme::MUTED,
                );
                if auto {
                    theme::status_dot(
                        ui,
                        theme::GREEN,
                        &format!(
                            "Автоподключение: {}",
                            if server.is_empty() {
                                "адрес не задан"
                            } else {
                                &server
                            }
                        ),
                    );
                } else {
                    theme::status_dot(ui, theme::FAINT, "Автоподключение выключено");
                }
                if !ready {
                    theme::label(
                        ui,
                        "Будет установлен при первом запуске",
                        10.0,
                        theme::FAINT,
                    );
                }
            });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let play = ui
                    .allocate_ui_with_layout(
                        Vec2::new(112.0, 44.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            theme::primary_button(
                                ui,
                                if ready {
                                    "Играть"
                                } else {
                                    "Установить"
                                },
                                !app.busy && !app.playing,
                                Some(if ready { Icon::Play } else { Icon::Download }),
                            )
                            .clicked()
                        },
                    )
                    .inner;
                if play {
                    app.play_profile(ui.ctx(), profile.clone());
                }
                if !managed {
                    if icon_button(ui, &profile.config.slug, Icon::Trash, "Удалить профиль")
                    {
                        app.dialog = Dialog::DeleteProfile(profile.clone());
                    }
                    if icon_button(ui, &profile.config.slug, Icon::Sliders, "Настроить") {
                        app.dialog = Dialog::Profile(ProfileForm::edit(profile));
                    }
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
