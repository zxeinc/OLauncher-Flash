//! Scalable UI glyphs from the bundled Lucide font (see assets/icons/lucide.css).
use super::{colors, draw_focus_ring, keyboard_activated, Icon};
use eframe::egui::{self, vec2, Color32, FontFamily, FontId, Painter, Pos2, Rect, Ui};

/// Доступные значки интерфейса.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Art {
    Library,
    Blocks,
    Potion,
    Settings,
    SlidersHorizontal,
    Image,
    Folder,
    User,
    FileText,
    Package,
    Play,
    Download,
    Search,
    Reload,
    Plus,
    Check,
    ChevronRight,
    Trash,
    Puzzle,
    Close,
}

pub(super) const FAMILY: &str = "lucide";

fn font(size: f32) -> FontId {
    FontId::new(size * 0.875, FontFamily::Name(FAMILY.into()))
}

impl Art {
    fn glyph(self) -> char {
        match self {
            Self::Library => '\u{e100}',
            Self::Blocks => '\u{e4fa}',
            Self::Potion => '\u{e0d5}',
            Self::Settings => '\u{e154}',
            Self::SlidersHorizontal => '\u{e29a}',
            Self::Image => '\u{e0f6}',
            Self::Folder => '\u{e0d7}',
            Self::User => '\u{e468}',
            Self::FileText => '\u{e0cc}',
            Self::Package => '\u{e129}',
            Self::Play => '\u{e13c}',
            Self::Download => '\u{e0b2}',
            Self::Search => '\u{e151}',
            Self::Reload => '\u{e145}',
            Self::Plus => '\u{e13d}',
            Self::Check => '\u{e06c}',
            Self::ChevronRight => '\u{e06f}',
            Self::Trash => '\u{e18e}',
            Self::Puzzle => '\u{e29c}',
            Self::Close => '\u{e1b2}',
        }
    }
}

pub fn paint(painter: &Painter, center: Pos2, size: f32, art: Art, color: Color32) {
    let galley = painter.layout_no_wrap(art.glyph().to_string(), font(size), color);
    // Center the visible shape independently of the font's baseline and bearings.
    let offset = if art == Art::Play {
        vec2(size / 24., 0.)
    } else {
        egui::Vec2::ZERO
    };
    painter.galley(
        center + offset - galley.mesh_bounds.center().to_vec2(),
        galley,
        color,
    );
}

pub fn close_button(ui: &mut Ui) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(22., 22.), egui::Sense::click());
    let response = response.on_hover_text("Закрыть");
    if response.hovered() {
        ui.painter().rect_filled(rect, 4., colors().surface_3);
    }
    if response.has_focus() {
        draw_focus_ring(ui, rect, 4, 0.);
    }
    paint(ui.painter(), rect.center(), 18., Art::Close, colors().text);
    keyboard_activated(ui, &response)
}

fn art(kind: Icon) -> Art {
    match kind {
        Icon::Layers => Art::Image,
        Icon::Sliders => Art::SlidersHorizontal,
        Icon::Play => Art::Play,
        Icon::Download => Art::Download,
        Icon::Folder => Art::Folder,
        Icon::Search => Art::Search,
        Icon::Refresh => Art::Reload,
        Icon::Plus => Art::Plus,
        Icon::Check => Art::Check,
        Icon::User => Art::User,
        Icon::Chevron => Art::ChevronRight,
        Icon::Trash => Art::Trash,
        Icon::Logs => Art::FileText,
        Icon::Mods => Art::Puzzle,
    }
}

pub fn icon(painter: &Painter, rect: Rect, kind: Icon, color: Color32) {
    let size = rect.width().min(rect.height());
    paint(painter, rect.center(), size, art(kind), color);
}

pub fn settings(ui: &Ui, center: Pos2, kind: Icon, color: Color32) {
    let art = match kind {
        Icon::Sliders => Art::SlidersHorizontal,
        Icon::Layers => Art::Image,
        Icon::Folder => Art::Folder,
        Icon::User => Art::User,
        Icon::Logs => Art::FileText,
        _ => Art::Settings,
    };
    paint(ui.painter(), center, 24.0, art, color);
}

pub fn tab(ui: &mut Ui, art: Art, label: &str, selected: bool) -> bool {
    let font = super::proportional(15.);
    let width = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), colors().text)
        .size()
        .x;
    let (r, response) = ui.allocate_exact_size(vec2(width + 42., 32.), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, label)
    });
    let hover = response.hovered();
    if hover {
        ui.painter().rect_filled(r, 6., colors().surface_3);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if response.has_focus() {
        draw_focus_ring(ui, r, 6, 0.);
    }
    let icon_color = if selected {
        colors().accent
    } else if hover {
        colors().text
    } else {
        colors().muted
    };
    paint(
        ui.painter(),
        r.left_center() + vec2(16., 0.),
        24.,
        art,
        icon_color,
    );
    ui.painter().text(
        r.left_center() + vec2(35., 0.),
        egui::Align2::LEFT_CENTER,
        label,
        font,
        if selected {
            colors().accent
        } else if hover {
            colors().text
        } else {
            colors().muted
        },
    );
    if selected {
        ui.painter().hline(
            r.x_range(),
            r.bottom() + 4.,
            egui::Stroke::new(2.5_f32, colors().accent),
        );
    }
    keyboard_activated(ui, &response)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ARTS: [Art; 20] = [
        Art::Library,
        Art::Blocks,
        Art::Potion,
        Art::Settings,
        Art::SlidersHorizontal,
        Art::Image,
        Art::Folder,
        Art::User,
        Art::FileText,
        Art::Package,
        Art::Play,
        Art::Download,
        Art::Search,
        Art::Reload,
        Art::Plus,
        Art::Check,
        Art::ChevronRight,
        Art::Trash,
        Art::Puzzle,
        Art::Close,
    ];
    #[test]
    fn lucide_icons_are_distinct_and_fit_controls() {
        let ctx = egui::Context::default();
        super::super::install(&ctx, "winter");
        let path = std::env::var_os("OLAUNCHER_ICON_SHEET");
        let mut sheet = image::RgbImage::new(ARTS.len() as u32 * 54, 8 * 54);
        for (line, scale) in [1., 1.25, 1.5, 2.].into_iter().enumerate() {
            ctx.set_pixels_per_point(scale);
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                ctx.fonts(|fonts| {
                    let mut used = std::collections::HashSet::new();
                    for (i, art) in ARTS.iter().enumerate() {
                        assert!(used.insert(art.glyph()));
                        assert!(fonts.has_glyph(&font(24.), art.glyph()), "{art:?}");
                        let galley = fonts.layout_no_wrap(
                            art.glyph().to_string(),
                            font(24.),
                            Color32::WHITE,
                        );
                        let bounds = galley.mesh_bounds.size();
                        assert!(
                            bounds.min_elem() > 5. && bounds.max_elem() <= 24.,
                            "{art:?} {bounds:?}"
                        );
                        if path.is_none() {
                            continue;
                        }
                        let uv = galley.rows[0].glyphs[0].uv_rect;
                        let atlas = fonts.image();
                        let [w, h] = [0, 1].map(|axis| (uv.max[axis] - uv.min[axis]) as i32);
                        for (mode, (bg, fg)) in [
                            ([236., 244., 252.], [23., 83., 159.]),
                            ([24., 26., 42.], [216., 226., 250.]),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            for y in 0..54 {
                                for x in 0..54 {
                                    let dx = x - (54 - w) / 2;
                                    let dy = y - (54 - h) / 2;
                                    let a = if (0..w).contains(&dx) && (0..h).contains(&dy) {
                                        atlas.pixels[(uv.min[1] as usize + dy as usize)
                                            * atlas.size[0]
                                            + uv.min[0] as usize
                                            + dx as usize]
                                    } else {
                                        0.
                                    };
                                    let rgb =
                                        [0, 1, 2].map(|k| (bg[k] + (fg[k] - bg[k]) * a) as u8);
                                    sheet.put_pixel(
                                        i as u32 * 54 + x as u32,
                                        (line + mode * 4) as u32 * 54 + y as u32,
                                        image::Rgb(rgb),
                                    );
                                }
                            }
                        }
                    }
                });
            });
        }
        if let Some(path) = path {
            sheet.save(path).unwrap();
        }
    }
}
