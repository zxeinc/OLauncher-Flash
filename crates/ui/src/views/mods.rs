use crate::app::{App, Dialog, ModsView, ProfileForm, Tab};
use crate::theme::{self, Icon};
use eframe::egui::{self, Align, Layout, Ui};
use okruga_core::manifest::LoaderKind;
use okruga_core::modrinth::SearchHit;

pub fn mods(app: &mut App, ui: &mut Ui) {
    ui.horizontal(|ui| {
        theme::title(ui, "Каталог модов", 29.0);
        ui.add_space(8.0);
        theme::label(
            ui,
            "Магазин Modrinth: поиск, фильтры, карточки и установка в один клик",
            11.0,
            theme::colors().muted,
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if theme::secondary_button(ui, "В библиотеку", true).clicked() {
                app.set_tab(ui.ctx(), Tab::Profiles);
            }
        });
    });
    ui.add_space(10.0);

    let targets: Vec<_> = app
        .all_instances()
        .into_iter()
        .filter(App::instance_has_mods)
        .collect();
    if targets.is_empty() {
        theme::surface().show(ui, |ui| {
            ui.set_width(ui.available_width());
            theme::title(ui, "Нет профиля с загрузчиком", 20.0);
            theme::label(
                ui,
                "Моды можно ставить только в профиль с Fabric, Quilt, Forge или NeoForge.",
                12.0,
                theme::colors().muted,
            );
            ui.add_space(8.0);
            if theme::primary_button_sized(
                ui,
                "Создать профиль с Fabric",
                320.0,
                true,
                Some(Icon::Plus),
            )
            .clicked()
            {
                app.dialog = Dialog::Profile(ProfileForm::create(
                    app.releases
                        .first()
                        .cloned()
                        .unwrap_or_else(|| "1.21.1".to_string()),
                    Some(LoaderKind::Fabric),
                ));
            }
        });
        return;
    }

    let current = app
        .mods_target()
        .map(|instance| instance.config.slug.clone())
        .unwrap_or_default();
    let current_name = targets
        .iter()
        .find(|instance| instance.config.slug == current)
        .map(|instance| instance.config.name.clone())
        .unwrap_or_else(|| "Выберите профиль".to_string());
    let target = app.mods_target();

    ui.horizontal(|ui| {
        theme::label(ui, "Профиль:", 11.5, theme::colors().muted);
        let mut changed = false;
        egui::ComboBox::from_id_salt("mods-target")
            .selected_text(current_name)
            .width(320.0)
            .show_ui(ui, |ui| {
                for instance in &targets {
                    let selected = instance.config.slug == current;
                    let text = format!(
                        "{} · {} · {}",
                        instance.config.name,
                        instance.config.minecraft,
                        instance
                            .config
                            .loader
                            .as_ref()
                            .map(|loader| loader.kind.label())
                            .unwrap_or("Vanilla")
                    );
                    if ui.selectable_label(selected, text).clicked() && !selected {
                        app.mods_slug = Some(instance.config.slug.clone());
                        changed = true;
                    }
                }
            });
        if let Some(target) = &target {
            theme::label(
                ui,
                &format!(
                    "{} · {} мод(ов) · {}",
                    target.config.minecraft,
                    target.config.mods.len(),
                    if target.config.ready {
                        "готов"
                    } else {
                        "нужно установить"
                    }
                ),
                10.5,
                theme::colors().faint,
            );
        }
        if changed {
            app.reset_mods_store(ui.ctx());
        }
    });
    ui.add_space(6.0);

    let mut view = app.mods_view;
    ui.horizontal(|ui| {
        for choice in [ModsView::Store, ModsView::Installed] {
            if theme::chip(ui, choice.title(), view == choice, true).clicked() {
                view = choice;
            }
        }
        if view == ModsView::Installed {
            if let Some(target) = &target {
                theme::label(
                    ui,
                    &format!("{} мод(ов)", target.config.mods.len()),
                    10.5,
                    theme::colors().faint,
                );
            }
        } else if app.mods_total > 0 {
            theme::label(
                ui,
                &format!("{} модов в каталоге", app.mods_total),
                10.5,
                theme::colors().faint,
            );
        }
    });
    app.mods_view = view;
    ui.add_space(6.0);

    match view {
        ModsView::Store => store(app, ui),
        ModsView::Installed => installed(app, ui, target),
    }
}

fn store(app: &mut App, ui: &mut Ui) {
    app.ensure_mods_store(ui.ctx());

    let frame = egui::Frame::new()
        .fill(theme::colors().surface)
        .stroke(egui::Stroke::new(1.0_f32, theme::colors().border))
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::symmetric(14, 12));
    let outer_width = ui.available_width();
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let button_width = 92.0;
            let response = ui.add(
                egui::TextEdit::singleline(&mut app.mods_query)
                    .id(egui::Id::new("mods-search"))
                    .hint_text("Поиск модов: sodium, iris, lithium, create…")
                    .desired_width((ui.available_width() - button_width - 22.0).max(140.0)),
            );
            if app.mods_focus_search {
                response.request_focus();
                app.mods_focus_search = false;
            }
            if response.changed() {
                app.mods_query_dirty_at = Some(ui.input(|input| input.time));
            }
            let enter = ui.input(|input| input.key_pressed(egui::Key::Enter));
            if (response.has_focus() && enter)
                || theme::primary_button_sized(
                    ui,
                    "Найти",
                    92.0,
                    !app.mods_loading_more,
                    Some(Icon::Search),
                )
                .clicked()
            {
                app.search_mods_tab(ui.ctx());
            }
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            let mut sort = app.mods_sort;
            egui::ComboBox::from_id_salt("mods-sort")
                .selected_text(sort.label())
                .width(180.0)
                .show_ui(ui, |ui| {
                    for choice in [
                        okruga_core::modrinth::Sort::Relevance,
                        okruga_core::modrinth::Sort::Downloads,
                        okruga_core::modrinth::Sort::Follows,
                        okruga_core::modrinth::Sort::Newest,
                        okruga_core::modrinth::Sort::Updated,
                    ] {
                        ui.selectable_value(&mut sort, choice, choice.label());
                    }
                });
            if sort != app.mods_sort {
                app.mods_sort = sort;
                app.search_mods_tab(ui.ctx());
            }
            let categories = app.mods_categories.clone();
            if !categories.is_empty() {
                if theme::chip(ui, "Все", app.mods_category.is_none(), true).clicked()
                    && app.mods_category.is_some()
                {
                    app.mods_category = None;
                    app.search_mods_tab(ui.ctx());
                }
                let top_count = if outer_width < 760.0 { 0 } else { 4 };
                let selected_index = app
                    .mods_category
                    .as_ref()
                    .and_then(|name| categories.iter().position(|tag| &tag.name == name));
                if let Some(index) = selected_index.filter(|index| *index >= top_count) {
                    let tag = categories[index].clone();
                    if theme::chip(ui, &category_label(&tag.name), true, true).clicked() {
                        app.mods_category = None;
                        app.search_mods_tab(ui.ctx());
                    }
                }
                for tag in categories.iter().take(top_count) {
                    let selected = app.mods_category.as_deref() == Some(tag.name.as_str());
                    if theme::chip(ui, &category_label(&tag.name), selected, true).clicked() {
                        app.mods_category = if selected {
                            None
                        } else {
                            Some(tag.name.clone())
                        };
                        app.search_mods_tab(ui.ctx());
                    }
                }
                let mut choose: Option<Option<String>> = None;
                egui::ComboBox::from_id_salt("mods-cat-more")
                    .selected_text("Ещё…")
                    .width(130.0)
                    .show_ui(ui, |ui| {
                        for tag in &categories {
                            let selected = app.mods_category.as_deref() == Some(tag.name.as_str());
                            if ui
                                .selectable_label(selected, category_label(&tag.name))
                                .clicked()
                            {
                                choose = Some(Some(tag.name.clone()));
                            }
                        }
                        if app.mods_category.is_some() && ui.button("Сбросить фильтр").clicked()
                        {
                            choose = Some(None);
                        }
                    });
                if let Some(choice) = choose {
                    app.mods_category = choice;
                    app.search_mods_tab(ui.ctx());
                }
            }
        });
        if app.mods_loading {
            ui.horizontal(|ui| {
                ui.spinner();
                theme::label(ui, "Ищем на Modrinth…", 10.5, theme::colors().muted);
            });
        } else if app.mods_busy {
            ui.horizontal(|ui| {
                ui.spinner();
                theme::label(ui, "Ставим мод и зависимости…", 10.5, theme::colors().muted);
            });
        } else if let Some(error) = &app.mods_error {
            ui.horizontal(|ui| {
                theme::label(ui, error, 10.5, theme::colors().red);
            });
        }
    });
    ui.add_space(8.0);

    let installed_projects: Vec<String> = app
        .mods_target()
        .map(|instance| {
            instance
                .config
                .mods
                .iter()
                .map(|entry| entry.project.to_lowercase())
                .collect()
        })
        .unwrap_or_default();
    let hits = app.mods_results.clone();
    let busy = app.mods_busy || app.busy || app.playing;

    if hits.is_empty() && !app.mods_loading {
        theme::surface().show(ui, |ui| {
            ui.set_width(ui.available_width());
            theme::title(ui, "Ничего не нашлось", 18.0);
            theme::label(
                ui,
                "Попробуйте другой запрос, снимите фильтр категории или измените сортировку.",
                11.5,
                theme::colors().muted,
            );
        });
        return;
    }

    let height = ui.available_height().max(80.0);
    let mut scroll = egui::ScrollArea::vertical()
        .id_salt("mods-store")
        .auto_shrink([false, false])
        .max_height(height);
    if app.mods_reset_scroll {
        scroll = scroll.vertical_scroll_offset(0.0);
    }
    scroll.show(ui, |ui| {
        let usable = (outer_width - 32.0).max(240.0);
        let columns = (((usable + 12.0) / 260.0).floor() as usize).clamp(1, 4);
        let card_width =
            ((usable - 12.0 * (columns.saturating_sub(1)) as f32) / columns as f32).max(240.0);
        let mut add: Option<SearchHit> = None;
        let mut details: Option<SearchHit> = None;
        for chunk in hits.chunks(columns) {
            ui.horizontal_top(|ui| {
                for hit in chunk {
                    let installed = installed_projects
                        .iter()
                        .any(|project| project == &hit.slug.to_lowercase());
                    let card = store_card(ui, app, hit, card_width, installed, busy);
                    if let Some(action) = card {
                        match action {
                            CardAction::Add => add = Some(hit.clone()),
                            CardAction::Details => details = Some(hit.clone()),
                        }
                    }
                }
            });
            ui.add_space(4.0);
        }
        if let Some(hit) = add {
            app.add_mod(ui.ctx(), hit.slug.clone());
        } else if let Some(hit) = details {
            app.open_mod_details(ui.ctx(), hit);
        }

        ui.add_space(8.0);
        if app.mods_results.len() < app.mods_total {
            let more = app.mods_total - app.mods_results.len();
            ui.horizontal(|ui| {
                if theme::secondary_button(
                    ui,
                    &format!("Показать ещё · осталось {more}"),
                    !app.mods_loading_more,
                )
                .clicked()
                {
                    app.load_more_mods(ui.ctx());
                }
                if app.mods_loading_more {
                    ui.spinner();
                    theme::label(
                        ui,
                        "Загружаем следующую страницу…",
                        10.5,
                        theme::colors().muted,
                    );
                }
            });
        } else if !hits.is_empty() {
            theme::label(ui, "Это все совпадения", 10.0, theme::colors().faint);
        }
    });
    app.mods_reset_scroll = false;
}

enum CardAction {
    Add,
    Details,
}

fn store_card(
    ui: &mut Ui,
    app: &mut App,
    hit: &SearchHit,
    width: f32,
    installed: bool,
    busy: bool,
) -> Option<CardAction> {
    let mut action = None;
    let mut add_clicked = false;
    let mut details_clicked = false;

    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 302.0), egui::Sense::click());
    let painter = ui.painter();
    painter.rect_filled(rect, egui::CornerRadius::same(12), theme::colors().surface);
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(12),
        egui::Stroke::new(
            1.0_f32,
            if response.hovered() {
                theme::colors().accent_dim
            } else {
                theme::colors().border
            },
        ),
        egui::StrokeKind::Inside,
    );
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let content = rect.shrink2(egui::vec2(12.0, 12.0));
    let cover_rect = egui::Rect::from_min_size(content.min, egui::vec2(content.width(), 118.0));
    if let Some(url) = hit.gallery.first() {
        mod_cover(ui, app, url, cover_rect);
    } else {
        let fill = hit
            .color
            .map(|color| {
                theme::lerp(
                    theme::colors().surface_2,
                    egui::Color32::from_rgb(
                        ((color >> 16) & 0xFF) as u8,
                        ((color >> 8) & 0xFF) as u8,
                        (color & 0xFF) as u8,
                    ),
                    0.18,
                )
            })
            .unwrap_or(theme::colors().surface_2);
        ui.painter()
            .rect_filled(cover_rect, egui::CornerRadius::same(8), fill);
        ui.painter().rect_stroke(
            cover_rect,
            egui::CornerRadius::same(8),
            egui::Stroke::new(1.0_f32, theme::colors().border),
            egui::StrokeKind::Inside,
        );
        let texture = hit.icon_url.as_ref().and_then(|url| {
            app.request_mod_image(ui.ctx(), url);
            app.mod_icon_cache.get(url)
        });
        if let Some(texture) = texture {
            let mut cover_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(cover_rect)
                    .layout(Layout::centered_and_justified(egui::Direction::LeftToRight)),
            );
            cover_ui.set_clip_rect(cover_rect.intersect(ui.clip_rect()));
            cover_ui.add(
                egui::Image::new(egui::load::SizedTexture::new(
                    texture.id(),
                    egui::vec2(58.0, 58.0),
                ))
                .corner_radius(egui::CornerRadius::same(12)),
            );
        } else {
            theme::icon(
                ui.painter(),
                egui::Rect::from_center_size(cover_rect.center(), egui::Vec2::splat(40.0)),
                Icon::Mods,
                theme::colors().faint,
            );
        }
    }

    let below = egui::Rect::from_min_max(
        egui::pos2(content.left(), cover_rect.bottom() + 8.0),
        content.max,
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(below)
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(content.intersect(ui.clip_rect()));
    child.spacing_mut().item_spacing.y = 4.0;

    child.horizontal_top(|ui| {
        app.mod_thumb(ui, hit.icon_url.as_deref(), egui::vec2(34.0, 34.0));
        ui.vertical(|ui| {
            ui.set_width((below.width() - 34.0 - 8.0).max(100.0));
            ui.add(
                egui::Label::new(
                    egui::RichText::new(&hit.title)
                        .font(theme::proportional(14.0))
                        .color(theme::colors().text),
                )
                .truncate(),
            );
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!(
                        "{} · {}",
                        if hit.author.is_empty() {
                            hit.slug.as_str()
                        } else {
                            hit.author.as_str()
                        },
                        crate::app::format_count(hit.downloads, "загрузка", "загрузки", "загрузок")
                    ))
                    .font(theme::proportional(11.0))
                    .color(theme::colors().faint),
                )
                .truncate(),
            );
        });
    });
    child.add(
        egui::Label::new(
            egui::RichText::new(shorten(&hit.description, 90))
                .font(theme::proportional(12.0))
                .color(theme::colors().muted),
        )
        .truncate(),
    );
    child.horizontal(|ui| {
        for category in hit
            .categories
            .iter()
            .filter(|category| {
                !matches!(category.as_str(), "fabric" | "quilt" | "forge" | "neoforge")
            })
            .take(if installed || width < 285. { 1 } else { 2 })
        {
            tag_badge(ui, &category_label(category), theme::colors().accent);
        }
        if installed {
            tag_badge(ui, "В профиле", theme::colors().green);
        }
    });
    // Кнопки прижимаем к низу карточки.
    let bottom = egui::Rect::from_min_max(
        egui::pos2(content.left(), content.bottom() - 40.0),
        content.max,
    );
    let mut buttons = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(bottom)
            .layout(Layout::left_to_right(Align::Center)),
    );
    buttons.set_clip_rect(content.intersect(ui.clip_rect()));
    if buttons
        .add(egui::Button::new(
            egui::RichText::new("Подробнее")
                .font(theme::proportional(10.5))
                .color(theme::colors().muted),
        ))
        .clicked()
    {
        details_clicked = true;
    }
    buttons.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if installed {
            tag_badge(ui, "Установлен", theme::colors().faint);
        } else if ui
            .add_enabled(
                !busy,
                egui::Button::new(
                    egui::RichText::new("Добавить")
                        .font(theme::proportional(11.5))
                        .color(theme::colors().accent_ink),
                )
                .fill(theme::colors().accent)
                .min_size(egui::vec2(104.0, 28.0)),
            )
            .clicked()
        {
            add_clicked = true;
        }
    });

    if response.clicked() && !add_clicked && !details_clicked {
        details_clicked = true;
    }
    if add_clicked {
        action = Some(CardAction::Add);
    } else if details_clicked {
        action = Some(CardAction::Details);
    }
    action
}

pub(super) fn installed(
    app: &mut App,
    ui: &mut Ui,
    target: Option<okruga_core::instance::Instance>,
) {
    let Some(target) = target else {
        return;
    };
    #[derive(Clone, Copy)]
    enum Action {
        Remove,
        Toggle,
        Update,
    }
    let mut action: Option<(usize, Action)> = None;
    let mut install = false;
    let mods_dir = target.mods_dir();
    let all_present = target.config.mods.iter().all(|entry| {
        entry.filename.is_empty()
            || mods_dir.join(&entry.filename).is_file()
            || mods_dir
                .join(format!("{}.disabled", entry.filename))
                .is_file()
    });

    theme::surface().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            theme::title(ui, "Установленные моды", 18.0);
            theme::label(
                ui,
                &format!("{} · {}", target.config.minecraft, target.config.name),
                10.5,
                theme::colors().faint,
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::secondary_button(ui, "Открыть папку модов", true).clicked()
                {
                    App::open_path(&target.mods_dir());
                }
            });
        });
        if target.config.mods.is_empty() {
            theme::label(
                ui,
                "Пока нет модов. Откройте «Магазин» и добавьте первый мод.",
                11.5,
                theme::colors().muted,
            );
            return;
        }
        if app.mods_busy {
            ui.horizontal(|ui| {
                ui.spinner();
                theme::label(ui, "Ставим мод и зависимости…", 10.5, theme::colors().muted);
            });
        }
        let height = (ui.available_height() - 40.0).max(220.0);
        egui::ScrollArea::vertical()
            .id_salt("mods-installed")
            .auto_shrink([false, false])
            .max_height(height)
            .show(ui, |ui| {
                for (index, entry) in target.config.mods.iter().enumerate() {
                    egui::Frame::new()
                        .fill(theme::colors().surface_2)
                        .stroke(egui::Stroke::new(1.0_f32, theme::colors().border))
                        .corner_radius(egui::CornerRadius::same(9))
                        .inner_margin(egui::Margin::same(9))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let present = entry.filename.is_empty()
                                || mods_dir.join(&entry.filename).is_file()
                                || mods_dir
                                    .join(format!("{}.disabled", entry.filename))
                                    .is_file();
                            ui.horizontal(|ui| {
                                uv_switch(ui, entry.enabled);
                                ui.vertical(|ui| {
                                    theme::label(
                                        ui,
                                        &entry.name,
                                        12.5,
                                        if entry.enabled {
                                            theme::colors().text
                                        } else {
                                            theme::colors().faint
                                        },
                                    );
                                    theme::label(
                                        ui,
                                        &format!(
                                            "{} · {}",
                                            entry.project,
                                            shorten(&entry.version_id, 24)
                                        ),
                                        9.5,
                                        theme::colors().faint,
                                    );
                                    if !present {
                                        theme::label(
                                            ui,
                                            "файл отсутствует — нажмите «Установить изменения»",
                                            9.0,
                                            theme::colors().red,
                                        );
                                    }
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.small_button("Убрать").clicked() {
                                        action = Some((index, Action::Remove));
                                    }
                                    if !entry.project.is_empty()
                                        && ui.small_button("Обновить").clicked()
                                    {
                                        action = Some((index, Action::Update));
                                    }
                                    if ui
                                        .small_button(if entry.enabled {
                                            "Выключить"
                                        } else {
                                            "Включить"
                                        })
                                        .clicked()
                                    {
                                        action = Some((index, Action::Toggle));
                                    }
                                });
                            });
                        });
                    ui.add_space(3.0);
                }
            });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if (!target.config.ready || !all_present)
                && theme::secondary_button(ui, "Установить изменения", true).clicked()
            {
                install = true;
            }
            theme::label(
                ui,
                "После добавления, удаления или отключения модов профиль нужно установить заново.",
                9.5,
                theme::colors().faint,
            );
        });
    });

    if install {
        app.install_instance(ui.ctx(), target.clone(), false);
        return;
    }
    if let Some((index, action)) = action {
        match action {
            Action::Remove => {
                if let Some(entry) = target.config.mods.get(index) {
                    app.dialog = Dialog::RemoveMod {
                        index,
                        name: entry.name.clone(),
                    };
                }
            }
            Action::Toggle => app.toggle_mod(ui.ctx(), index),
            Action::Update => app.update_mod(ui.ctx(), index),
        }
    }
}

fn uv_switch(ui: &mut Ui, enabled: bool) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(30.0, 17.0), egui::Sense::hover());
    let fill = if enabled {
        theme::colors().accent
    } else {
        theme::colors().surface_3
    };
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::same(9), fill);
    let knob_x = if enabled {
        rect.right() - 8.5
    } else {
        rect.left() + 8.5
    };
    ui.painter().circle_filled(
        egui::Pos2::new(knob_x, rect.center().y),
        6.0,
        if enabled {
            theme::colors().accent_ink
        } else {
            theme::colors().faint
        },
    );
}

fn mod_cover(ui: &mut Ui, app: &mut App, url: &str, rect: egui::Rect) {
    app.request_mod_image(ui.ctx(), url);
    let Some(texture) = app.mod_icon_cache.get(url) else {
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(8), theme::colors().surface_2);
        theme::icon(
            ui.painter(),
            egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(36.0)),
            Icon::Mods,
            theme::colors().faint,
        );
        return;
    };
    let source = texture.size_vec2();
    let target = rect.width() / rect.height().max(1.0);
    let source_aspect = source.x / source.y.max(1.0);
    let mut uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    if source_aspect > target {
        let width = (target / source_aspect).min(1.0);
        uv.min.x = (1.0 - width) * 0.5;
        uv.max.x = uv.min.x + width;
    } else {
        let height = (source_aspect / target).min(1.0);
        uv.min.y = (1.0 - height) * 0.5;
        uv.max.y = uv.min.y + height;
    }
    let mut cover_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::centered_and_justified(egui::Direction::LeftToRight)),
    );
    cover_ui.set_clip_rect(rect.intersect(ui.clip_rect()));
    cover_ui.add(
        egui::Image::new(egui::load::SizedTexture::new(texture.id(), rect.size()))
            .uv(uv)
            .corner_radius(egui::CornerRadius::same(8)),
    );
}

fn category_label(name: &str) -> String {
    crate::app::category_label(name)
}

fn tag_badge(ui: &mut Ui, text: &str, color: egui::Color32) {
    crate::app::tag_badge(ui, text, color);
}

fn shorten(value: &str, limit: usize) -> String {
    let mut text: String = value.chars().take(limit).collect();
    if value.chars().count() > limit {
        text.push('…');
    }
    text
}
