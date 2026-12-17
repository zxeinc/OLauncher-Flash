//! Виджеты и оформление лаунчера.

mod palette;
pub mod pixel;
pub use palette::{colors, PALETTES};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Pos2, Rect,
    Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2,
};

/// Ответ кастомного виджета: `.clicked()` учитывает и мышь, и Enter/Space.
pub struct ActionResponse {
    response: Response,
    activated: bool,
}

impl ActionResponse {
    pub fn clicked(&self) -> bool {
        self.activated
    }
}

impl std::ops::Deref for ActionResponse {
    type Target = Response;

    fn deref(&self) -> &Self::Target {
        &self.response
    }
}

fn keyboard_activated(ui: &Ui, response: &Response) -> bool {
    let pressed = response.has_focus()
        && ui.input(|input| {
            input.key_pressed(egui::Key::Enter) || input.key_pressed(egui::Key::Space)
        });
    if pressed {
        ui.input_mut(|input| {
            input.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
            input.consume_key(egui::Modifiers::NONE, egui::Key::Space);
        });
    }
    response.clicked() || pressed
}

fn draw_focus_ring(ui: &Ui, rect: Rect, radius: u8, inset: f32) {
    ui.painter().rect_stroke(
        rect.shrink(inset),
        CornerRadius::same(radius),
        Stroke::new(1.5_f32, colors().text),
        StrokeKind::Inside,
    );
}

const DISPLAY: &str = "display";
const BODY: &str = "body";
const MONO: &str = "mono";
const BRAND: &str = "brand";

pub fn install(ctx: &egui::Context, theme: &str) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        BODY.to_string(),
        FontData::from_static(include_bytes!("../assets/fonts/GolosText.ttf")).into(),
    );
    fonts.font_data.insert(
        MONO.to_string(),
        FontData::from_static(include_bytes!("../assets/fonts/JetBrainsMono.ttf")).into(),
    );
    fonts.font_data.insert(
        BRAND.to_string(),
        FontData::from_static(include_bytes!("../assets/fonts/RussoOne-Regular.ttf")).into(),
    );
    fonts
        .families
        .get_mut(&FontFamily::Proportional)
        .unwrap()
        .insert(0, BODY.to_string());
    fonts
        .families
        .get_mut(&FontFamily::Monospace)
        .unwrap()
        .insert(0, MONO.to_string());
    fonts
        .families
        .insert(FontFamily::Name(DISPLAY.into()), vec![BODY.to_string()]);
    fonts
        .families
        .insert(FontFamily::Name(BRAND.into()), vec![BRAND.to_string()]);
    ctx.set_fonts(fonts);
    apply(ctx, theme);
}

/// Надпись-логотип OLauncher: первая буква цвета темы, остальное — основным цветом текста.
pub fn brand(ui: &mut Ui) {
    let font = FontId::new(23.0, FontFamily::Name(BRAND.into()));
    let format = |color| egui::text::TextFormat {
        font_id: font.clone(),
        color,
        ..Default::default()
    };
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    job.append("O", 0.0, format(colors().accent));
    job.append("Launcher", 0.0, format(colors().text));
    let galley = ui.fonts(|fonts| fonts.layout_job(job));
    let (rect, _) = ui.allocate_exact_size(Vec2::new(galley.size().x + 6.0, 32.0), Sense::hover());
    ui.painter().galley(
        Pos2::new(
            rect.left() + 1.0,
            rect.center().y - galley.size().y * 0.5 - 0.5,
        ),
        galley,
        colors().text,
    );
}

pub fn apply(ctx: &egui::Context, theme: &str) {
    let palette = palette::select(theme);
    let mut style = (*ctx.style()).clone();
    style.visuals = if palette.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    style.visuals.override_text_color = Some(colors().text);
    style.visuals.panel_fill = colors().bg;
    style.visuals.window_fill = colors().surface_2;
    style.visuals.window_stroke = Stroke::new(1.0_f32, colors().border);
    style.visuals.extreme_bg_color = palette.surface;
    style.visuals.faint_bg_color = colors().surface_2;
    style.visuals.selection.bg_fill = palette.accent_dim;
    style.visuals.selection.stroke = Stroke::new(1.0_f32, colors().accent);
    style.visuals.widgets.noninteractive.bg_fill = colors().surface;
    style.visuals.widgets.noninteractive.weak_bg_fill = colors().surface;
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, colors().border);
    style.visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, colors().text);
    style.visuals.widgets.inactive.weak_bg_fill = colors().surface_2;
    style.visuals.widgets.inactive.bg_fill = colors().surface_2;
    style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, colors().text);
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, colors().border);
    style.visuals.widgets.hovered.weak_bg_fill = colors().surface_3;
    style.visuals.widgets.hovered.bg_fill = colors().surface_3;
    style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, colors().text);
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, colors().muted);
    style.visuals.widgets.active.weak_bg_fill = colors().accent_dim;
    style.visuals.widgets.active.bg_fill = colors().accent_dim;
    style.visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, colors().text);
    style.visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, colors().accent_dim);
    for widget in [
        &mut style.visuals.widgets.noninteractive,
        &mut style.visuals.widgets.inactive,
        &mut style.visuals.widgets.hovered,
        &mut style.visuals.widgets.active,
    ] {
        widget.corner_radius = CornerRadius::same(6);
    }
    style.spacing.item_spacing = egui::vec2(10.0, 10.0);
    style.spacing.button_padding = egui::vec2(16.0, 8.0);
    style.spacing.interact_size.y = 34.0;
    style.text_styles.insert(
        egui::TextStyle::Heading,
        FontId::new(26.0, FontFamily::Name(DISPLAY.into())),
    );
    style.text_styles.insert(
        egui::TextStyle::Body,
        FontId::new(14.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        FontId::new(14.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Small,
        FontId::new(11.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Monospace,
        FontId::new(12.5, FontFamily::Monospace),
    );

    ctx.set_theme(if palette.dark {
        egui::ThemePreference::Dark
    } else {
        egui::ThemePreference::Light
    });
    ctx.set_style_of(egui::Theme::Dark, style.clone());
    ctx.set_style_of(egui::Theme::Light, style);
}

pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(DISPLAY.into()))
}

pub fn proportional(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn title(ui: &mut Ui, text: &str, size: f32) {
    ui.label(RichText::new(text).font(display(size)).color(colors().text));
}

pub fn label(ui: &mut Ui, text: &str, size: f32, color: Color32) {
    ui.label(RichText::new(text).font(proportional(size)).color(color));
}

pub fn surface() -> egui::Frame {
    egui::Frame::new()
        .fill(colors().surface)
        .stroke(Stroke::new(1.0_f32, colors().border))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::same(18))
}

pub fn profile_row(
    ui: &mut Ui,
    name: &str,
    detail: &str,
    art: pixel::Art,
    selected: bool,
) -> ActionResponse {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 58.0), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, name)
    });
    let palette = colors();
    let painter = ui.painter_at(rect);
    let fill = if selected {
        palette.accent_dim
    } else if response.hovered() {
        palette.surface_3
    } else {
        palette.surface
    };
    painter.rect_filled(rect, 8, fill);
    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 27.0, rect.center().y),
        Vec2::splat(20.0),
    );
    let badge = icon_rect.expand(7.0);
    painter.rect_filled(
        badge,
        8,
        if selected {
            palette.surface
        } else {
            palette.surface_3
        },
    );
    pixel::paint(&painter, icon_rect.center(), 20.0, art, palette.accent);
    let left = badge.right() + 10.0;
    for (text, offset, size, color) in [
        (name, 12.0, 15.0, palette.text),
        (detail, 33.0, 11.5, palette.muted),
    ] {
        let mut job =
            egui::text::LayoutJob::simple_singleline(text.to_owned(), proportional(size), color);
        job.wrap.max_width = (rect.right() - left - 12.0).max(0.0);
        job.wrap.max_rows = 1;
        let galley = ui.fonts(|fonts| fonts.layout_job(job));
        painter.galley(Pos2::new(left, rect.top() + offset), galley, color);
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if response.has_focus() {
        draw_focus_ring(ui, rect, 8, 1.0);
    }
    let activated = keyboard_activated(ui, &response);
    ActionResponse {
        response,
        activated,
    }
}

#[derive(Clone, Copy)]
pub enum Icon {
    Layers,
    Sliders,
    Play,
    Download,
    Folder,
    Search,
    Refresh,
    Plus,
    Check,
    User,
    Chevron,
    Trash,
    Logs,
    Mods,
}

pub fn modal_backdrop(ctx: &egui::Context) {
    egui::Area::new(egui::Id::new("modal-backdrop"))
        .order(egui::Order::Middle)
        .fixed_pos(Pos2::ZERO)
        .show(ctx, |ui| {
            let rect = ctx.screen_rect();
            let response = ui.allocate_rect(rect, Sense::click());
            ui.painter()
                .rect_filled(rect, CornerRadius::ZERO, Color32::from_black_alpha(150));
            if response.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Default);
            }
        });
}

pub fn icon(painter: &egui::Painter, rect: Rect, kind: Icon, color: Color32) {
    pixel::icon(painter, rect, kind, color);
}

pub fn nav_item(ui: &mut Ui, id: &str, kind: Icon, label: &str, selected: bool) -> ActionResponse {
    nav_item_enabled(ui, id, kind, label, selected, true)
}

pub fn nav_item_enabled(
    ui: &mut Ui,
    id: &str,
    kind: Icon,
    label: &str,
    selected: bool,
    enabled: bool,
) -> ActionResponse {
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), 42.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let selected_t =
        ui.ctx()
            .animate_bool_with_time(egui::Id::new((id, "sel")), selected && enabled, 0.16);
    let hover_t = ui.ctx().animate_bool_with_time(
        egui::Id::new((id, "hover")),
        response.hovered() && enabled,
        0.12,
    );
    let painter = ui.painter();
    if selected_t > 0.01 {
        painter.rect_filled(
            rect,
            CornerRadius::same(9),
            lerp(colors().surface, colors().accent_dim, selected_t),
        );
        let bar = Rect::from_center_size(
            Pos2::new(rect.left() + 1.5, rect.center().y),
            Vec2::new(2.0, 20.0 * selected_t),
        );
        painter.rect_filled(bar, CornerRadius::same(2), colors().accent);
    } else if hover_t > 0.01 {
        painter.rect_filled(
            rect,
            CornerRadius::same(9),
            lerp(colors().surface, colors().surface_3, hover_t),
        );
    }
    let icon_color = if !enabled {
        colors().faint
    } else if selected {
        colors().accent
    } else {
        colors().muted
    };
    pixel::settings(
        ui,
        Pos2::new(rect.left() + 22., rect.center().y),
        kind,
        icon_color,
    );
    painter.text(
        Pos2::new(rect.left() + 42.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        proportional(14.0),
        if !enabled {
            colors().faint
        } else if selected {
            colors().text
        } else {
            colors().muted
        },
    );
    if response.hovered() && enabled {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if enabled && response.has_focus() {
        draw_focus_ring(ui, rect, 9, 1.0);
    }
    let activated = keyboard_activated(ui, &response);
    ActionResponse {
        response,
        activated,
    }
}

pub fn primary_button(
    ui: &mut Ui,
    text: &str,
    enabled: bool,
    icon_kind: Option<Icon>,
) -> ActionResponse {
    primary_button_sized(ui, text, ui.available_width(), enabled, icon_kind)
}

pub fn primary_button_sized(
    ui: &mut Ui,
    text: &str,
    width: f32,
    enabled: bool,
    icon_kind: Option<Icon>,
) -> ActionResponse {
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(width, 48.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let hover =
        ui.ctx()
            .animate_bool_with_time(egui::Id::new(("primary", text)), response.hovered(), 0.12);
    let fill = if !enabled {
        colors().surface_2
    } else if hover > 0.5 {
        colors().accent_hover
    } else {
        colors().accent
    };
    ui.painter().rect_filled(rect, CornerRadius::same(10), fill);
    let text_color = if enabled {
        colors().accent_ink
    } else {
        colors().faint
    };
    let font = proportional(15.0);
    let galley = ui.fonts(|fonts| fonts.layout_no_wrap(text.to_string(), font.clone(), text_color));
    let gap = 8.0;
    let icon_size = 16.0;
    let icon_width = if icon_kind.is_some() {
        icon_size + gap
    } else {
        0.0
    };
    let total = galley.size().x + icon_width;
    let mut x = rect.center().x - total * 0.5;
    if let Some(kind) = icon_kind {
        let icon_rect = Rect::from_center_size(
            Pos2::new(x + icon_size * 0.5, rect.center().y),
            Vec2::splat(icon_size),
        );
        icon(ui.painter(), icon_rect, kind, text_color);
        x += icon_width;
    }
    ui.painter().galley(
        Pos2::new(x, rect.center().y - galley.size().y * 0.5),
        galley,
        text_color,
    );
    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if enabled && response.has_focus() {
        draw_focus_ring(ui, rect, 8, 2.0);
    }
    let activated = keyboard_activated(ui, &response);
    ActionResponse {
        response,
        activated,
    }
}

pub fn secondary_button(ui: &mut Ui, text: &str, enabled: bool) -> ActionResponse {
    let text_width = ui.fonts(|fonts| {
        fonts
            .layout_no_wrap(text.to_string(), proportional(13.5), colors().text)
            .size()
            .x
    });
    let width = (text_width + 36.0).max(96.0).min(ui.available_width());
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(width, 38.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let hover = ui.ctx().animate_bool_with_time(
        egui::Id::new(("secondary", text)),
        response.hovered(),
        0.12,
    );
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        CornerRadius::same(9),
        if hover > 0.5 {
            colors().surface_3
        } else {
            Color32::TRANSPARENT
        },
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(9),
        Stroke::new(
            1.0_f32,
            if hover > 0.5 {
                colors().muted
            } else {
                colors().border
            },
        ),
        StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        proportional(13.5),
        if enabled {
            colors().text
        } else {
            colors().faint
        },
    );
    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if enabled && response.has_focus() {
        draw_focus_ring(ui, rect, 9, 1.0);
    }
    let activated = keyboard_activated(ui, &response);
    ActionResponse {
        response,
        activated,
    }
}

pub fn chip(ui: &mut Ui, text: &str, selected: bool, enabled: bool) -> ActionResponse {
    let width = ui.fonts(|fonts| {
        fonts
            .layout_no_wrap(text.to_string(), proportional(12.5), colors().text)
            .size()
            .x
    }) + 24.0;
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(width, 30.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let hover =
        ui.ctx()
            .animate_bool_with_time(egui::Id::new(("chip", text)), response.hovered(), 0.1);
    let painter = ui.painter();
    let fill = if selected {
        colors().accent_dim
    } else if hover > 0.5 && enabled {
        colors().surface_3
    } else {
        Color32::TRANSPARENT
    };
    painter.rect_filled(rect, CornerRadius::same(8), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(
            1.0_f32,
            if selected {
                colors().accent
            } else {
                colors().border
            },
        ),
        StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        proportional(12.5),
        if !enabled {
            colors().faint
        } else if selected {
            colors().accent
        } else {
            colors().muted
        },
    );
    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if enabled && response.has_focus() {
        draw_focus_ring(ui, rect, 8, 1.0);
    }
    let activated = keyboard_activated(ui, &response);
    ActionResponse {
        response,
        activated,
    }
}

pub fn progress(ui: &mut Ui, fraction: f32, stage: &str, detail: &str) {
    ui.horizontal(|ui| {
        label(ui, stage, 12.0, colors().muted);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            label(ui, detail, 11.0, colors().faint);
        });
    });
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(3), colors().surface_2);
    let filled = Rect::from_min_size(
        rect.min,
        Vec2::new(rect.width() * fraction.clamp(0.0, 1.0), rect.height()),
    );
    painter.rect_filled(filled, CornerRadius::same(3), colors().accent);
    if fraction > 0.02 && fraction < 0.99 {
        let time = ui.input(|input| input.time) as f32;
        let x = rect.left() + rect.width() * fraction;
        let alpha = (120.0 + 80.0 * (time * 3.0).sin()) as u8;
        painter.rect_filled(
            Rect::from_min_size(
                Pos2::new(x - 20.0, rect.top()),
                Vec2::new(20.0, rect.height()),
            ),
            CornerRadius::same(3),
            colors().accent_ink.gamma_multiply(alpha as f32 / 510.0),
        );
    }
}

pub fn divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, colors().border);
}

pub fn status_dot(ui: &mut Ui, color: Color32, text: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 3.0, color);
        label(ui, text, 11.5, colors().muted);
    });
}

pub fn lerp(from: Color32, to: Color32, t: f32) -> Color32 {
    let blend = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
    Color32::from_rgb(
        blend(from.r(), to.r()),
        blend(from.g(), to.g()),
        blend(from.b(), to.b()),
    )
}

#[cfg(test)]
mod focus_tests {
    use super::*;
    use eframe::egui;

    fn raw(events: Vec<egui::Event>) -> egui::RawInput {
        egui::RawInput {
            focused: true,
            events,
            ..Default::default()
        }
    }

    fn key(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::default(),
        }
    }

    #[test]
    fn enter_activates_focused_primary_button() {
        let ctx = egui::Context::default();
        let mut id = None;
        let _ = ctx.run(raw(vec![]), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let response = primary_button_sized(ui, "OK", 120.0, true, None);
                id = Some(response.id);
                assert!(!response.clicked());
            });
        });
        let id = id.expect("button id");
        ctx.memory_mut(|memory| memory.request_focus(id));

        let mut clicked = false;
        let _ = ctx.run(raw(vec![key(egui::Key::Enter)]), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let response = primary_button_sized(ui, "OK", 120.0, true, None);
                clicked = response.clicked();
            });
        });
        assert!(clicked);
    }

    #[test]
    fn tab_focuses_custom_widgets_and_space_activates() {
        let ctx = egui::Context::default();
        let mut ids = Vec::new();
        let _ = ctx.run(raw(vec![]), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let first = primary_button_sized(ui, "One", 100.0, true, None);
                let second = secondary_button(ui, "Two", true);
                let third = chip(ui, "Three", false, true);
                ids = vec![first.id, second.id, third.id];
            });
        });
        assert_eq!(ids.len(), 3);
        assert!(ctx.memory(|memory| memory.focused()).is_none());

        let _ = ctx.run(raw(vec![key(egui::Key::Tab)]), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                primary_button_sized(ui, "One", 100.0, true, None);
                secondary_button(ui, "Two", true);
                chip(ui, "Three", false, true);
            });
        });
        let focused = ctx.memory(|memory| memory.focused()).expect("tab focus");
        assert!(ids.contains(&focused), "focus went to an unexpected widget");

        let _ = ctx.run(raw(vec![key(egui::Key::Tab)]), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                primary_button_sized(ui, "One", 100.0, true, None);
                secondary_button(ui, "Two", true);
                chip(ui, "Three", false, true);
            });
        });
        let next = ctx
            .memory(|memory| memory.focused())
            .expect("second tab focus");
        assert!(ids.contains(&next));
        assert_ne!(focused, next, "Tab did not move focus");

        let mut clicked = false;
        let _ = ctx.run(raw(vec![key(egui::Key::Space)]), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                clicked = primary_button_sized(ui, "One", 100.0, true, None).clicked()
                    || secondary_button(ui, "Two", true).clicked()
                    || chip(ui, "Three", false, true).clicked();
            });
        });
        assert!(clicked);
    }

    #[test]
    fn disabled_widget_is_not_focusable() {
        let ctx = egui::Context::default();
        let mut id = None;
        let _ = ctx.run(raw(vec![]), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let response = primary_button_sized(ui, "Off", 100.0, false, None);
                id = Some(response.id);
            });
        });
        let id = id.unwrap();
        ctx.memory_mut(|memory| memory.request_focus(id));
        let mut clicked = false;
        let _ = ctx.run(raw(vec![key(egui::Key::Enter)]), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                clicked = primary_button_sized(ui, "Off", 100.0, false, None).clicked();
            });
        });
        assert!(!clicked);
    }
}
