use crate::app::{App, BuildMode, Tab};
use crate::theme::{self, Icon};
use eframe::egui::{self, Align, Layout, Ui};

pub fn builds(app: &mut App, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            theme::title(ui, "Импорт сборки", 29.0);
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if theme::secondary_button(ui, "В библиотеку", true).clicked() {
                app.set_tab(ui.ctx(), Tab::Profiles);
            }
        });
    });
    ui.add_space(14.0);

    theme::surface().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            for mode in [BuildMode::Link, BuildMode::File, BuildMode::Json] {
                if theme::chip(ui, mode.label(), app.build_mode == mode, true).clicked()
                    && app.build_mode != mode
                {
                    app.build_mode = mode;
                    app.invalidate_build_preview();
                }
            }
        });
        ui.add_space(6.0);
        let mut input_changed = false;
        match app.build_mode {
            BuildMode::Json => {
                let response = ui.add(
                    egui::TextEdit::multiline(&mut app.build_input)
                        .hint_text("{\n  \"minecraft\": \"1.21.1\",\n  \"loader\": \"fabric\",\n  \"mods\": [\"sodium\", \"iris\"]\n}")
                        .desired_rows(10)
                        .desired_width(f32::INFINITY)
                        .font(theme::mono(12.0)),
                );
                input_changed |= response.changed();
            }
            BuildMode::File => {
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 150.0).max(100.0);
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut app.build_input)
                            .hint_text("Путь к .json или .mrpack")
                            .desired_width(width),
                    );
                    input_changed |= response.changed();
                    if ui.button("Выбрать файл…").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Сборка", &["json", "mrpack"])
                            .pick_file()
                        {
                            app.build_input = path.display().to_string();
                            app.invalidate_build_preview();
                        }
                    }
                });
            }
            BuildMode::Link => {
                let response = ui.add(
                    egui::TextEdit::singleline(&mut app.build_input)
                        .hint_text("Ссылка на репозиторий GitHub или JSON-сборку")
                        .desired_width(f32::INFINITY),
                );
                input_changed |= response.changed();
                ui.collapsing("Путь к файлу в репозитории", |ui| {
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut app.build_path)
                            .hint_text("Например, config/build.json")
                            .desired_width(f32::INFINITY),
                    );
                    input_changed |= response.changed();
                });
            }
        }
        if input_changed {
            app.invalidate_build_preview();
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if theme::primary_button_sized(
                ui,
                "Проверить сборку",
                200.0,
                !app.build_busy && !app.busy && !app.playing && !app.mods_busy
                    && !app.build_input.trim().is_empty(),
                Some(Icon::Search),
            )
            .clicked()
            {
                app.resolve_build_input(ui.ctx());
            }
            if app.build_busy {
                ui.spinner();
                theme::label(ui, "Читаем и разрешаем моды…", 10.5, theme::colors().muted);
            }
        });
        if let Some(error) = &app.build_error {
            ui.add_space(4.0);
            theme::label(ui, error, 11.0, theme::colors().red);
        }
        theme::label(
            ui,
            "Поддерживаются Fabric, Quilt, Forge, NeoForge, JSON и .mrpack. Моды — Modrinth или .jar из GitHub-репозитория (обновления проверяются при каждом запуске).",
            10.0,
            theme::colors().faint,
        );
    });

    if let Some(preview) = app.build_preview.clone() {
        ui.add_space(14.0);
        theme::surface().show(ui, |ui| {
            ui.set_width(ui.available_width());
            theme::label(ui, "ПРЕВЬЮ СБОРКИ", 10.0, theme::colors().faint);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    theme::title(ui, &preview.fetched.spec.name, 22.0);
                    theme::label(
                        ui,
                        &format!(
                            "Minecraft {} · {} · {} мод(ов)",
                            preview.fetched.spec.minecraft,
                            preview
                                .resolved
                                .loader
                                .as_ref()
                                .map(|loader| format!("{} {}", loader.kind.label(), loader.version))
                                .unwrap_or_else(|| "Vanilla".to_string()),
                            preview.resolved.mods.len()
                        ),
                        11.5,
                        theme::colors().muted,
                    );
                    theme::label(
                        ui,
                        &format!("Источник: {}", preview.fetched.source.label()),
                        10.0,
                        theme::colors().faint,
                    );
                    if let Some(path) = &preview.fetched.path {
                        theme::label(ui, &format!("Файл: {path}"), 10.0, theme::colors().faint);
                    }
                    if preview
                        .resolved
                        .mods
                        .iter()
                        .any(|entry| entry.git_sha1.is_some())
                    {
                        theme::label(
                            ui,
                            "Моды из GitHub: изменения репозитория проверяются при каждом запуске",
                            10.0,
                            theme::colors().faint,
                        );
                    }
                    if !preview.fetched.alternatives.is_empty() {
                        theme::label(
                            ui,
                            "Другие JSON/архивы в репозитории:",
                            9.5,
                            theme::colors().faint,
                        );
                        for path in &preview.fetched.alternatives {
                            if ui.link(path).clicked() {
                                app.build_path = path.clone();
                                app.resolve_build_input(ui.ctx());
                            }
                        }
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if theme::primary_button_sized(
                        ui,
                        "Установить и играть",
                        190.0,
                        !app.busy && !app.playing && !app.mods_busy && !app.build_busy,
                        Some(Icon::Play),
                    )
                    .clicked()
                    {
                        app.start_build_install(ui.ctx(), true);
                    }
                    if theme::secondary_button(
                        ui,
                        "Установить",
                        !app.busy && !app.playing && !app.mods_busy && !app.build_busy,
                    )
                    .clicked()
                    {
                        app.start_build_install(ui.ctx(), false);
                    }
                });
            });
            for warning in &preview.resolved.warnings {
                theme::label(ui, &format!("• {warning}"), 10.5, theme::colors().accent);
            }
            ui.add_space(8.0);
            theme::divider(ui);
            ui.add_space(6.0);
            theme::label(ui, "МОДЫ", 10.0, theme::colors().faint);
            egui::ScrollArea::vertical()
                .max_height(230.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for entry in &preview.resolved.mods {
                        ui.horizontal(|ui| {
                            theme::label(ui, &entry.name, 12.0, theme::colors().text);
                            let detail = if !entry.version_id.is_empty() {
                                entry.version_id.clone()
                            } else {
                                entry
                                    .git_sha1
                                    .as_deref()
                                    .map(|sha| {
                                        format!("git {}", sha.chars().take(8).collect::<String>())
                                    })
                                    .unwrap_or_default()
                            };
                            theme::label(ui, &detail, 9.5, theme::colors().faint);
                            if entry.filename != entry.name {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    theme::label(ui, &entry.filename, 9.5, theme::colors().faint);
                                });
                            }
                        });
                    }
                });
        });
    }
}
