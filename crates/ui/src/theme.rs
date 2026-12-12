//! Визуальный язык лаунчера: тёплый графит, латунный акцент, зимний воздух.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Pos2, Rect,
    Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2,
};

pub const BG: Color32 = Color32::from_rgb(9, 15, 17);
pub const BG_DEEP: Color32 = Color32::from_rgb(6, 11, 13);
pub const SIDEBAR: Color32 = Color32::from_rgb(13, 21, 23);
pub const SURFACE: Color32 = Color32::from_rgb(17, 27, 30);
pub const SURFACE_2: Color32 = Color32::from_rgb(22, 35, 39);
pub const SURFACE_3: Color32 = Color32::from_rgb(28, 44, 48);
pub const BORDER: Color32 = Color32::from_rgb(38, 56, 60);
pub const TEXT: Color32 = Color32::from_rgb(233, 231, 222);
pub const MUTED: Color32 = Color32::from_rgb(139, 154, 152);
pub const FAINT: Color32 = Color32::from_rgb(95, 110, 109);
pub const ACCENT: Color32 = Color32::from_rgb(214, 164, 76);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(232, 185, 95);
pub const ACCENT_DIM: Color32 = Color32::from_rgb(120, 92, 44);
pub const ACCENT_INK: Color32 = Color32::from_rgb(26, 20, 9);
pub const GREEN: Color32 = Color32::from_rgb(126, 176, 138);
pub const RED: Color32 = Color32::from_rgb(210, 110, 96);
pub const FOCUS: Color32 = Color32::from_rgb(240, 244, 238);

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
        Stroke::new(1.5, FOCUS),
        StrokeKind::Inside,
    );
}

const DISPLAY: &str = "display";
const BODY: &str = "body";
const MONO: &str = "mono";

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        BODY.to_string(),
        FontData::from_static(include_bytes!("../assets/fonts/GolosText.ttf")).into(),
    );
    fonts.font_data.insert(
        DISPLAY.to_string(),
        FontData::from_static(include_bytes!("../assets/fonts/RussoOne-Regular.ttf")).into(),
    );
    fonts.font_data.insert(
        MONO.to_string(),
        FontData::from_static(include_bytes!("../assets/fonts/JetBrainsMono.ttf")).into(),
    );
    fonts.font_data.insert(
        "lucide".to_string(),
        FontData::from_static(include_bytes!("../assets/icons/lucide.ttf")).into(),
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
    fonts.families.insert(
        FontFamily::Name(DISPLAY.into()),
        vec![DISPLAY.to_string(), BODY.to_string()],
    );
    fonts.families.insert(
        FontFamily::Name("lucide".into()),
        vec!["lucide".to_string()],
    );
    ctx.set_fonts(fonts);

    let mut style = (*ctx.style()).clone();
    style.visuals = egui::Visuals::dark();
    style.visuals.override_text_color = Some(TEXT);
    style.visuals.panel_fill = BG;
    style.visuals.window_fill = SURFACE_2;
    style.visuals.window_stroke = Stroke::new(1.0, BORDER);
    style.visuals.extreme_bg_color = Color32::from_rgb(10, 18, 20);
    style.visuals.faint_bg_color = SURFACE_2;
    style.visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(214, 164, 76, 46);
    style.visuals.selection.stroke = Stroke::new(1.0, ACCENT);
    style.visuals.widgets.noninteractive.bg_fill = SURFACE;
    style.visuals.widgets.noninteractive.weak_bg_fill = SURFACE;
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    style.visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    style.visuals.widgets.inactive.weak_bg_fill = SURFACE_2;
    style.visuals.widgets.inactive.bg_fill = SURFACE_2;
    style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    style.visuals.widgets.hovered.weak_bg_fill = SURFACE_3;
    style.visuals.widgets.hovered.bg_fill = SURFACE_3;
    style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, MUTED);
    style.visuals.widgets.active.weak_bg_fill = ACCENT_DIM;
    style.visuals.widgets.active.bg_fill = ACCENT_DIM;
    style.visuals.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    style.visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT_DIM);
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

    ctx.set_theme(egui::ThemePreference::Dark);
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
    ui.label(RichText::new(text).font(display(size)).color(TEXT));
}

pub fn label(ui: &mut Ui, text: &str, size: f32, color: Color32) {
    ui.label(RichText::new(text).font(proportional(size)).color(color));
}

pub fn surface() -> egui::Frame {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::same(18))
}

pub fn paint_canvas(ui: &mut Ui, flakes: &mut [Snowflake], dt: f32, snow: bool) {
    let rect = ui.max_rect();
    let painter = ui.painter();
    let steps = 26;
    for step in 0..steps {
        let t0 = step as f32 / steps as f32;
        let t1 = (step + 1) as f32 / steps as f32;
        let color = lerp(BG, BG_DEEP, t0 * 0.75);
        painter.rect_filled(
            Rect::from_min_max(
                Pos2::new(rect.left(), rect.top() + rect.height() * t0),
                Pos2::new(rect.right(), rect.top() + rect.height() * t1),
            ),
            CornerRadius::ZERO,
            color,
        );
    }
    if snow {
        let time = ui.input(|input| input.time) as f32;
        for flake in flakes.iter_mut() {
            flake.y += flake.speed * dt;
            flake.x += (flake.drift + (time * 0.25 + flake.phase).sin() * 0.001) * dt;
            if flake.y > 1.04 {
                flake.y = -0.04;
            }
            if flake.x < -0.04 {
                flake.x = 1.04;
            } else if flake.x > 1.04 {
                flake.x = -0.04;
            }
            let alpha = (10.0 + 18.0 * flake.depth) as u8;
            painter.circle_filled(
                Pos2::new(
                    rect.left() + flake.x * rect.width(),
                    rect.top() + flake.y * rect.height(),
                ),
                flake.size,
                Color32::from_rgba_unmultiplied(235, 241, 238, alpha),
            );
        }
    }
}

pub struct Snowflake {
    x: f32,
    y: f32,
    speed: f32,
    size: f32,
    drift: f32,
    phase: f32,
    depth: f32,
}

pub fn snowflakes(count: usize) -> Vec<Snowflake> {
    let mut seed = 0x0C1D_2E3Fu32;
    let mut random = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / 16_777_216.0
    };
    (0..count)
        .map(|_| {
            let depth = 0.3 + random() * 0.7;
            Snowflake {
                x: random(),
                y: random(),
                speed: 0.008 + random() * 0.025,
                size: 0.7 + depth * 1.4,
                drift: (random() - 0.5) * 0.01,
                phase: random() * std::f32::consts::TAU,
                depth,
            }
        })
        .collect()
}

#[derive(Clone, Copy)]
pub enum Icon {
    Home,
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
    Snowflake,
    Builds,
    Mods,
}

impl Icon {
    pub fn glyph(self) -> char {
        match self {
            Self::Home => '\u{e0f5}',
            Self::Layers => '\u{e529}',
            Self::Sliders => '\u{e29a}',
            Self::Play => '\u{e13c}',
            Self::Download => '\u{e0b2}',
            Self::Folder => '\u{e0d7}',
            Self::Search => '\u{e151}',
            Self::Refresh => '\u{e145}',
            Self::Plus => '\u{e13d}',
            Self::Check => '\u{e06c}',
            Self::User => '\u{e19f}',
            Self::Chevron => '\u{e06f}',
            Self::Trash => '\u{e18e}',
            Self::Logs => '\u{e45f}',
            Self::Snowflake => '\u{e165}',
            Self::Builds => '\u{e36a}',
            Self::Mods => '\u{e129}',
        }
    }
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
    let size = rect.width().min(rect.height()) * 0.96;
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        kind.glyph().to_string(),
        FontId::new(size, FontFamily::Name("lucide".into())),
        color,
    );
}

pub fn logo(painter: &egui::Painter, rect: Rect, color: Color32) {
    icon(painter, rect, Icon::Snowflake, color);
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
            Color32::from_rgba_unmultiplied(214, 164, 76, (18.0 * selected_t) as u8),
        );
        let bar = Rect::from_center_size(
            Pos2::new(rect.left() + 1.5, rect.center().y),
            Vec2::new(2.0, 20.0 * selected_t),
        );
        painter.rect_filled(bar, CornerRadius::same(2), ACCENT);
    } else if hover_t > 0.01 {
        painter.rect_filled(
            rect,
            CornerRadius::same(9),
            Color32::from_rgba_unmultiplied(255, 255, 255, (10.0 * hover_t) as u8),
        );
    }
    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 22.0, rect.center().y),
        Vec2::splat(18.0),
    );
    icon(
        painter,
        icon_rect,
        kind,
        if !enabled {
            FAINT
        } else if selected {
            ACCENT
        } else {
            MUTED
        },
    );
    painter.text(
        Pos2::new(rect.left() + 42.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        proportional(14.0),
        if !enabled {
            FAINT
        } else if selected {
            TEXT
        } else {
            MUTED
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
        SURFACE_2
    } else if hover > 0.5 {
        ACCENT_HOVER
    } else {
        ACCENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(10), fill);
    let text_color = if enabled { ACCENT_INK } else { FAINT };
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
            .layout_no_wrap(text.to_string(), proportional(13.5), TEXT)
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
            SURFACE_3
        } else {
            Color32::TRANSPARENT
        },
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(9),
        Stroke::new(1.0, if hover > 0.5 { MUTED } else { BORDER }),
        StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        proportional(13.5),
        if enabled { TEXT } else { FAINT },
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
            .layout_no_wrap(text.to_string(), proportional(12.5), TEXT)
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
        Color32::from_rgba_unmultiplied(214, 164, 76, 30)
    } else if hover > 0.5 && enabled {
        SURFACE_3
    } else {
        Color32::TRANSPARENT
    };
    painter.rect_filled(rect, CornerRadius::same(8), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0, if selected { ACCENT } else { BORDER }),
        StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        proportional(12.5),
        if !enabled {
            FAINT
        } else if selected {
            ACCENT
        } else {
            MUTED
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
        label(ui, stage, 12.0, MUTED);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            label(ui, detail, 11.0, FAINT);
        });
    });
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(3), SURFACE_2);
    let filled = Rect::from_min_size(
        rect.min,
        Vec2::new(rect.width() * fraction.clamp(0.0, 1.0), rect.height()),
    );
    painter.rect_filled(filled, CornerRadius::same(3), ACCENT);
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
            Color32::from_rgba_unmultiplied(255, 236, 200, alpha),
        );
    }
}

pub fn divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, BORDER);
}

pub fn status_dot(ui: &mut Ui, color: Color32, text: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 3.0, color);
        label(ui, text, 11.5, MUTED);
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
