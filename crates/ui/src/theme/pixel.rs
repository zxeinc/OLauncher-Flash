//! Пиксельные значки из набора Pixelarticons (MIT, https://github.com/halfmage/pixelarticons).
//! Каждый значок — монохромная битовая карта 24×24, окрашивается одним цветом темы.

use super::{colors, draw_focus_ring, keyboard_activated, Icon};
use eframe::egui::{self, vec2, Color32, Mesh, Painter, Pos2, Rect, Ui};

pub type Bitmap = [u32; 24];

static LIBRARY: Bitmap = [
    0x000000, 0x000000, 0x000000, 0x000000, 0x000018, 0x000018, 0x019818, 0x019818, 0x019998,
    0x019998, 0x019998, 0x061998, 0x061998, 0x061998, 0x061998, 0x061998, 0x181998, 0x181998,
    0x181998, 0x181998, 0x181998, 0x000000, 0x000000, 0x000000,
];

static BLOCKS: Bitmap = [
    0x000000, 0x1f8000, 0x1f8000, 0x606000, 0x606000, 0x6061f8, 0x6061f8, 0x606606, 0x606606,
    0x1f8606, 0x1f8606, 0x000606, 0x000606, 0x01fffe, 0x01fffe, 0x060606, 0x060606, 0x060606,
    0x060606, 0x060606, 0x060606, 0x01fff8, 0x01fff8, 0x000000,
];

static POTION: Bitmap = [
    0x000000, 0x000000, 0x03ffc0, 0x03ffc0, 0x0300c0, 0x0300c0, 0x03ffc0, 0x03ffc0, 0x00c300,
    0x00c300, 0x0300c0, 0x0300c0, 0x0c0030, 0x0c0030, 0x0c0030, 0x0c0030, 0x0c0030, 0x0c0030,
    0x0c0030, 0x0c0030, 0x0ffff0, 0x0ffff0, 0x000000, 0x000000,
];

static SETTINGS: Bitmap = [
    0x000000, 0x000000, 0x03c000, 0x03c000, 0x0c3000, 0x0c3000, 0x3c3ffc, 0x3c3ffc, 0x0c3000,
    0x0c3000, 0x03c000, 0x03c000, 0x0003c0, 0x0003c0, 0x000c30, 0x000c30, 0x3ffc3c, 0x3ffc3c,
    0x000c30, 0x000c30, 0x0003c0, 0x0003c0, 0x000000, 0x000000,
];

static SLIDERS_HORIZONTAL: Bitmap = [
    0x000000, 0x000000, 0x006000, 0x006000, 0x3fe7fc, 0x3fe7fc, 0x006000, 0x006000, 0x000000,
    0x000180, 0x000180, 0x3ff9fc, 0x3ff9fc, 0x000180, 0x000180, 0x000000, 0x018000, 0x018000,
    0x3f9ffc, 0x3f9ffc, 0x018000, 0x018000, 0x000000, 0x000000,
];

static IMAGE: Bitmap = [
    0x000000, 0x000000, 0x0ffff0, 0x0ffff0, 0x30000c, 0x30000c, 0x30030c, 0x30030c, 0x300ccc,
    0x300ccc, 0x30030c, 0x30030c, 0x33000c, 0x33000c, 0x3ccc0c, 0x3ccc0c, 0x30330c, 0x30330c,
    0x30c0cc, 0x30c0cc, 0x0ffff0, 0x0ffff0, 0x000000, 0x000000,
];

static FOLDER: Bitmap = [
    0x000000, 0x000000, 0x000000, 0x000000, 0x0003f0, 0x0003f0, 0x0ffc0c, 0x0ffc0c, 0x30000c,
    0x30000c, 0x30000c, 0x30000c, 0x30000c, 0x30000c, 0x30000c, 0x30000c, 0x30000c, 0x30000c,
    0x0ffff0, 0x0ffff0, 0x000000, 0x000000, 0x000000, 0x000000,
];

static USER: Bitmap = [
    0x000000, 0x000000, 0x007e00, 0x007e00, 0x018180, 0x018180, 0x018180, 0x018180, 0x018180,
    0x018180, 0x007e00, 0x007e00, 0x000000, 0x000000, 0x00ff00, 0x00ff00, 0x0300c0, 0x0300c0,
    0x0c0030, 0x0c0030, 0x0c0030, 0x0c0030, 0x000000, 0x000000,
];

static FILE_TEXT: Bitmap = [
    0x000000, 0x000000, 0x00ffc0, 0x00ffc0, 0x033030, 0x033030, 0x0c3030, 0x0c3030, 0x0ff330,
    0x0ff330, 0x0c0030, 0x0c0030, 0x0cff30, 0x0cff30, 0x0c0030, 0x0c0030, 0x0cff30, 0x0cff30,
    0x0c0030, 0x0c0030, 0x03ffc0, 0x03ffc0, 0x000000, 0x000000,
];

static PACKAGE: Bitmap = [
    0x000000, 0x000000, 0x003c00, 0x003c00, 0x03c3c0, 0x03c3c0, 0x3c3c3c, 0x3c3c3c, 0x33c3cc,
    0x33c3cc, 0x303c0c, 0x303c0c, 0x30300c, 0x30300c, 0x30300c, 0x30300c, 0x3c303c, 0x3c303c,
    0x03f3c0, 0x03f3c0, 0x003c00, 0x003c00, 0x000000, 0x000000,
];

static PLAY: Bitmap = [
    0x000000, 0x000000, 0x000000, 0x000180, 0x000180, 0x000780, 0x000780, 0x001980, 0x001980,
    0x006180, 0x006180, 0x018180, 0x018180, 0x006180, 0x006180, 0x001980, 0x001980, 0x000780,
    0x000780, 0x000180, 0x000180, 0x000000, 0x000000, 0x000000,
];

static DOWNLOAD: Bitmap = [
    0x000000, 0x000000, 0x000000, 0x001800, 0x001800, 0x001800, 0x001800, 0x001800, 0x001800,
    0x001800, 0x001800, 0x01ff80, 0x01ff80, 0x007e00, 0x007e00, 0x181818, 0x181818, 0x180018,
    0x180018, 0x07ffe0, 0x07ffe0, 0x000000, 0x000000, 0x000000,
];

static SEARCH: Bitmap = [
    0x000000, 0x000000, 0x003fc0, 0x003fc0, 0x00c030, 0x00c030, 0x03000c, 0x03000c, 0x03000c,
    0x03000c, 0x03000c, 0x03000c, 0x03000c, 0x03000c, 0x00c030, 0x00c030, 0x033fc0, 0x033fc0,
    0x0c0000, 0x0c0000, 0x300000, 0x300000, 0x000000, 0x000000,
];

static RELOAD: Bitmap = [
    0x000000, 0x000000, 0x00c000, 0x00c000, 0x03c000, 0x03c000, 0x0ffff0, 0x0ffff0, 0x03c00c,
    0x03c00c, 0x00c00c, 0x30c00c, 0x30030c, 0x300300, 0x3003c0, 0x3003c0, 0x0ffff0, 0x0ffff0,
    0x0003c0, 0x0003c0, 0x000300, 0x000300, 0x000000, 0x000000,
];

static PLUS: Bitmap = [
    0x000000, 0x000000, 0x000000, 0x000000, 0x001800, 0x001800, 0x001800, 0x001800, 0x001800,
    0x001800, 0x001800, 0x0ffff0, 0x0ffff0, 0x001800, 0x001800, 0x001800, 0x001800, 0x001800,
    0x001800, 0x001800, 0x000000, 0x000000, 0x000000, 0x000000,
];

static CHECK: Bitmap = [
    0x000000, 0x000000, 0x000000, 0x000000, 0x000000, 0x000000, 0x0c0000, 0x0c0000, 0x030000,
    0x030000, 0x00c000, 0x00c000, 0x003030, 0x003030, 0x000cc0, 0x000cc0, 0x000300, 0x000300,
    0x000000, 0x000000, 0x000000, 0x000000, 0x000000, 0x000000,
];

static CHEVRON_RIGHT: Bitmap = [
    0x000000, 0x000000, 0x000000, 0x000000, 0x000000, 0x000300, 0x000300, 0x000c00, 0x000c00,
    0x003000, 0x003000, 0x00c000, 0x00c000, 0x003000, 0x003000, 0x000c00, 0x000c00, 0x000300,
    0x000300, 0x000000, 0x000000, 0x000000, 0x000000, 0x000000,
];

static TRASH: Bitmap = [
    0x000000, 0x000000, 0x007e00, 0x007e00, 0x018180, 0x018180, 0x3ffffc, 0x3ffffc, 0x0c0030,
    0x0c0030, 0x0c0030, 0x0c0030, 0x0c0030, 0x0c0030, 0x0c0030, 0x0c0030, 0x0c0030, 0x0c0030,
    0x0c0030, 0x0c0030, 0x03ffc0, 0x03ffc0, 0x000000, 0x000000,
];

static SPARKLES: Bitmap = [
    0x000000, 0x181800, 0x181800, 0x7e1800, 0x7e1800, 0x186600, 0x186600, 0x006600, 0x006600,
    0x0781e0, 0x0781e0, 0x78001e, 0x78001e, 0x0781e0, 0x0781e0, 0x006600, 0x006600, 0x006618,
    0x006618, 0x001866, 0x001866, 0x001818, 0x001818, 0x000000,
];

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
    Sparkles,
}

impl Art {
    fn bitmap(self) -> &'static Bitmap {
        match self {
            Self::Library => &LIBRARY,
            Self::Blocks => &BLOCKS,
            Self::Potion => &POTION,
            Self::Settings => &SETTINGS,
            Self::SlidersHorizontal => &SLIDERS_HORIZONTAL,
            Self::Image => &IMAGE,
            Self::Folder => &FOLDER,
            Self::User => &USER,
            Self::FileText => &FILE_TEXT,
            Self::Package => &PACKAGE,
            Self::Play => &PLAY,
            Self::Download => &DOWNLOAD,
            Self::Search => &SEARCH,
            Self::Reload => &RELOAD,
            Self::Plus => &PLUS,
            Self::Check => &CHECK,
            Self::ChevronRight => &CHEVRON_RIGHT,
            Self::Trash => &TRASH,
            Self::Sparkles => &SPARKLES,
        }
    }
}

/// Рисует значок одним цветом в квадрате со стороной `size` с центром `center`.
pub fn paint(painter: &Painter, center: Pos2, size: f32, art: Art, color: Color32) {
    let bitmap = art.bitmap();
    let mut mesh = Mesh::default();
    let scale = painter.ctx().pixels_per_point();
    let cell = size / 24.0;
    let edge = |p: f32, i: usize| ((p + (i as f32 - 12.0) * cell) * scale).round() / scale;
    for (y, bits) in bitmap.iter().enumerate() {
        let mut x = 0;
        while x < 24 {
            if bits & (1 << x) == 0 {
                x += 1;
                continue;
            }
            let start = x;
            while x < 24 && bits & (1 << x) != 0 {
                x += 1;
            }
            let top = edge(center.y, y);
            let bottom = edge(center.y, y + 1);
            mesh.add_colored_rect(
                Rect::from_min_max(
                    Pos2::new(edge(center.x, start), top),
                    Pos2::new(edge(center.x, x), bottom),
                ),
                color,
            );
        }
    }
    painter.add(mesh);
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
        Icon::Mods => Art::Sparkles,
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
    paint(ui.painter(), center, 20.0, art, color);
}

pub fn tab(ui: &mut Ui, art: Art, label: &str, selected: bool) -> bool {
    let font = super::proportional(15.);
    let width = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), colors().text)
        .size()
        .x;
    let (r, response) = ui.allocate_exact_size(vec2(width + 38., 32.), egui::Sense::click());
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
        r.left_center() + vec2(15., 0.),
        20.,
        art,
        icon_color,
    );
    ui.painter().text(
        r.left_center() + vec2(32., 0.),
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

    #[test]
    fn all_icons_are_valid_24_by_24() {
        let arts = [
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
            Art::Sparkles,
        ];
        for art in arts {
            let bitmap = art.bitmap();
            assert_eq!(bitmap.len(), 24);
            assert!(
                bitmap.iter().all(|row| row & !0xFF_FFFF == 0),
                "{art:?}: биты за пределами 24 колонок"
            );
            assert!(bitmap.iter().any(|row| *row != 0), "{art:?}: пустой значок");
        }
    }
}
