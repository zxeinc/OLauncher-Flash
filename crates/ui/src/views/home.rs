use crate::app::{App, JobKind};
use crate::theme::{self, Icon};
use eframe::egui::{self, Align, Layout, Sense, Ui, Vec2};
use okruga_core::catalog::VersionSpec;
use okruga_core::manifest::LoaderKind;

pub fn home(app: &mut App, ui: &mut Ui) {
    views_header(app, ui);

    if let Some(pack) = app.pack.clone() {
        theme::surface().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    theme::label(ui, "СБОРКА СЕРВЕРА", 10.0, theme::FAINT);
                    ui.label(
                        egui::RichText::new(format!("Округа · ревизия {}", pack.revision))
                            .font(theme::display(19.0))
                            .color(theme::TEXT),
                    );
                    let loader = pack
                        .loader
                        .as_ref()
                        .map(|loader| loader.kind.as_str().to_string())
                        .unwrap_or_else(|| "vanilla".to_string());
                    theme::label(
                        ui,
                        &format!(
                            "Minecraft {} · {} · {}",
                            pack.minecraft,
                            loader,
                            pack.server_address("bobik.sos-al.net")
                        ),
                        11.0,
                        theme::MUTED,
                    );
                    let (color, text) = match app.status {
                        okruga_core::pipeline::PackStatus::Current => (theme::GREEN, "готова"),
                        okruga_core::pipeline::PackStatus::Update { .. } => {
                            (theme::ACCENT, "есть обновление")
                        }
                        okruga_core::pipeline::PackStatus::Missing => {
                            (theme::FAINT, "не установлена")
                        }
                    };
                    theme::status_dot(ui, color, text);
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = if app.busy {
                        "ПОДОЖДИТЕ…"
                    } else if app.playing {
                        "ИГРА ИДЁТ"
                    } else {
                        "Играть на сервере"
                    };
                    let clicked = ui
                        .allocate_ui_with_layout(
                            Vec2::new(210.0, 48.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                theme::primary_button(
                                    ui,
                                    label,
                                    !app.busy && !app.playing,
                                    Some(Icon::Play),
                                )
                                .clicked()
                            },
                        )
                        .inner;
                    if clicked {
                        app.play_pack(ui.ctx());
                    }
                });
            });
        });
        ui.add_space(14.0);
    }

    if let Some(error) = &app.releases_error {
        let error = error.clone();
        theme::surface().show(ui, |ui| {
            theme::title(ui, "Не удалось получить список версий", 20.0);
            theme::label(ui, &error, 12.0, theme::RED);
            ui.add_space(6.0);
            if theme::secondary_button(ui, "Повторить", true).clicked() {
                app.load_releases(ui.ctx());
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
    let details_width = 310.0;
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

fn views_header(app: &mut App, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            theme::title(ui, "Главная", 29.0);
            theme::label(
                ui,
                "Релизы Minecraft, быстрый запуск и выбранный загрузчик",
                12.0,
                theme::MUTED,
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_button(ui, "refresh-releases", Icon::Refresh, "Обновить список") && !app.busy
            {
                app.load_releases(ui.ctx());
            }
            if let Some(release) = &app.selected_mc {
                theme::label(ui, release, 12.0, theme::FAINT);
            }
        });
    });
    ui.add_space(18.0);
}

fn version_list(app: &mut App, ui: &mut Ui) {
    // Поиск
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
        let total = app.releases.len();
        theme::label(ui, &format!("{total} релизов"), 11.0, theme::FAINT);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if theme::chip(ui, "Только установленные", app.installed_only, true).clicked()
            {
                app.installed_only = !app.installed_only;
            }
            if theme::chip(ui, "Сервер Округа", app.server_only, app.pack.is_some()).clicked()
            {
                app.server_only = !app.server_only;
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
                || [None, Some(LoaderKind::Fabric), Some(LoaderKind::Quilt)]
                    .iter()
                    .any(|loader| app.spec_installed(&VersionSpec::new((*id).clone(), *loader)))
        })
        .filter(|id| {
            !app.server_only
                || app
                    .pack
                    .as_ref()
                    .map(|pack| pack.minecraft == **id)
                    .unwrap_or(false)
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
        egui::Pos2::new(rect.left() + 14.0, rect.center().y - 8.0),
        egui::Align2::LEFT_CENTER,
        id,
        theme::mono(14.0),
        theme::TEXT,
    );
    painter.text(
        egui::Pos2::new(rect.left() + 14.0, rect.center().y + 10.0),
        egui::Align2::LEFT_CENTER,
        "Minecraft Java Edition",
        theme::proportional(10.0),
        theme::MUTED,
    );

    let installed: Vec<&str> = [
        (None, "V"),
        (Some(LoaderKind::Fabric), "F"),
        (Some(LoaderKind::Quilt), "Q"),
    ]
    .iter()
    .filter(|(loader, _)| app.spec_installed(&VersionSpec::new(id.to_string(), *loader)))
    .map(|(_, label)| *label)
    .collect();
    let is_server = app
        .pack
        .as_ref()
        .map(|pack| pack.minecraft == id)
        .unwrap_or(false);
    let mut x = rect.right() - if is_server { 102.0 } else { 34.0 };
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
    if is_server {
        let pill = egui::Rect::from_center_size(
            egui::Pos2::new(rect.right() - 62.0, rect.center().y),
            Vec2::new(62.0, 18.0),
        );
        painter.rect_filled(
            pill,
            egui::CornerRadius::same(9),
            egui::Color32::from_rgba_unmultiplied(214, 164, 76, 30),
        );
        painter.rect_stroke(
            pill,
            egui::CornerRadius::same(9),
            egui::Stroke::new(1.0, theme::ACCENT.gamma_multiply(0.6)),
            egui::StrokeKind::Inside,
        );
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(pill.left() + 11.0, pill.center().y),
            Vec2::splat(10.0),
        );
        theme::icon(painter, icon_rect, Icon::Server, theme::ACCENT);
        painter.text(
            egui::pos2(pill.left() + 19.0, pill.center().y),
            egui::Align2::LEFT_CENTER,
            "СЕРВЕР",
            theme::proportional(8.5),
            theme::ACCENT,
        );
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
        });
        if app.loader_loading && app.loader_version(LoaderKind::Fabric).is_none() {
            ui.horizontal(|ui| {
                ui.spinner();
                theme::label(ui, "Проверяем загрузчики…", 10.5, theme::FAINT);
            });
        }
        if let Some(version) = app.loader_version(match app.selected_loader {
            Some(LoaderKind::Quilt) => LoaderKind::Quilt,
            _ => LoaderKind::Fabric,
        }) {
            if app.selected_loader.is_some() {
                theme::label(
                    ui,
                    &format!("Версия загрузчика: {version}"),
                    10.5,
                    theme::FAINT,
                );
            }
        }

        let is_server = app
            .pack
            .as_ref()
            .map(|pack| pack.minecraft == minecraft)
            .unwrap_or(false);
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
            if is_server {
                ui.add_space(6.0);
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                theme::icon(ui.painter(), rect, Icon::Server, theme::ACCENT);
                theme::label(ui, "Сервер Округа", 10.5, theme::ACCENT);
            }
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
                        "{:.0} / {:.0} МБ",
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
