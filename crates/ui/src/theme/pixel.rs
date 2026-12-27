//! Пиксельные значки из набора Pixelarticons (MIT, https://github.com/halfmage/pixelarticons).
//! Адаптация для малых размеров. Одна клетка соответствует 2×2 точкам исходной сетки 24×24.

use super::{colors, draw_focus_ring, keyboard_activated, Icon};
use eframe::egui::{self, vec2, Color32, Mesh, Painter, Pos2, Rect, Ui};

// Десять клеток рисунка и по одной свободной клетке с каждой стороны.
// Фиксированная длина строки позволяет проверить ширину при компиляции.
type Bitmap = [&'static [u8; 10]; 10];

static LIBRARY: Bitmap = [
    b"#.........",
    b"#..#......",
    b"#..#.#.#..",
    b"#..#.#.#..",
    b"#..#.#.##.",
    b"#..#.#..#.",
    b"#..#.#..#.",
    b"#..#.#..##",
    b"#..#.#...#",
    b"#..#.#...#",
];

static BLOCKS: Bitmap = [
    b"......####",
    b"......#..#",
    b"####..#..#",
    b"#..#..####",
    b"#..#......",
    b"#..#######",
    b"####..#..#",
    b"#..#..#..#",
    b"#..#..#..#",
    b"##########",
];

static POTION: Bitmap = [
    b"..######..",
    b"..#....#..",
    b"..######..",
    b"...#..#...",
    b"..##..##..",
    b".##....##.",
    b".#......#.",
    b".#.####.#.",
    b".#......#.",
    b".########.",
];

static SETTINGS: Bitmap = [
    b".....###..",
    b"....##.##.",
    b"#####...##",
    b"....##.##.",
    b".....###..",
    b"..###.....",
    b".##.##....",
    b"##...#####",
    b".##.##....",
    b"..###.....",
];

static SLIDERS_HORIZONTAL: Bitmap = [
    b"..#.......",
    b"##########",
    b"..#.......",
    b".......#..",
    b"##########",
    b".......#..",
    b"..........",
    b"....#.....",
    b"##########",
    b"....#.....",
];

static IMAGE: Bitmap = [
    b"##########",
    b"#........#",
    b"#.....##.#",
    b"#.....##.#",
    b"#........#",
    b"#..##....#",
    b"#.####..##",
    b"###..#####",
    b"#.....##.#",
    b"##########",
];

static FOLDER: Bitmap = [
    b"..........",
    b"####......",
    b"#..#######",
    b"#........#",
    b"##########",
    b"#........#",
    b"#........#",
    b"#........#",
    b"##########",
    b"..........",
];

static USER: Bitmap = [
    b"...####...",
    b"..##..##..",
    b"..#....#..",
    b"..#....#..",
    b"..##..##..",
    b"...####...",
    b"..........",
    b"..######..",
    b".##....##.",
    b".#......#.",
];

static FILE_TEXT: Bitmap = [
    b".######...",
    b".#...###..",
    b".#...#.##.",
    b".#...####.",
    b".#......#.",
    b".#.####.#.",
    b".#......#.",
    b".#.####.#.",
    b".#......#.",
    b".########.",
];

static PACKAGE: Bitmap = [
    b"....##....",
    b"..######..",
    b"###....###",
    b"#.##..##.#",
    b"#..####..#",
    b"#...##...#",
    b"#...##...#",
    b"###.##.###",
    b"..######..",
    b"....##....",
];

static PLAY: Bitmap = [
    b".##.......",
    b".###......",
    b".#####....",
    b".######...",
    b".########.",
    b".########.",
    b".######...",
    b".#####....",
    b".###......",
    b".##.......",
];

static DOWNLOAD: Bitmap = [
    b"....##....",
    b"....##....",
    b"....##....",
    b".##.##.##.",
    b"..######..",
    b"...####...",
    b"....##....",
    b"#........#",
    b"#........#",
    b"##########",
];

static SEARCH: Bitmap = [
    b"..####....",
    b".##..##...",
    b"##....##..",
    b"#......#..",
    b"#......#..",
    b"##....##..",
    b".##..###..",
    b"..####.##.",
    b"........##",
    b".........#",
];

static RELOAD: Bitmap = [
    b"......#...",
    b"......##..",
    b".########.",
    b"##....##..",
    b"#.....#...",
    b"...#.....#",
    b"..##....##",
    b".########.",
    b"..##......",
    b"...#......",
];

static PLUS: Bitmap = [
    b"..........",
    b"....##....",
    b"....##....",
    b"....##....",
    b".########.",
    b".########.",
    b"....##....",
    b"....##....",
    b"....##....",
    b"..........",
];

static CHECK: Bitmap = [
    b"..........",
    b"........##",
    b".......###",
    b"......###.",
    b"##...###..",
    b"###.###...",
    b".#####....",
    b"..###.....",
    b"...#......",
    b"..........",
];

static CHEVRON_RIGHT: Bitmap = [
    b"..........",
    b"..##......",
    b"...##.....",
    b"....##....",
    b".....##...",
    b".....##...",
    b"....##....",
    b"...##.....",
    b"..##......",
    b"..........",
];

static TRASH: Bitmap = [
    b"...####...",
    b"...#..#...",
    b"##########",
    b".#......#.",
    b".#.#..#.#.",
    b".#.#..#.#.",
    b".#.#..#.#.",
    b".#.#..#.#.",
    b".#......#.",
    b".########.",
];

static SPARKLES: Bitmap = [
    b"....#...#.",
    b"....#..###",
    b"...###..#.",
    b"..##.##...",
    b"###...###.",
    b"..##.##...",
    b".#.###....",
    b"###.#...#.",
    b".#..#..###",
    b"........#.",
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
    painter.add(icon_mesh(
        center,
        size,
        art,
        color,
        painter.ctx().pixels_per_point(),
    ));
}

fn icon_mesh(center: Pos2, size: f32, art: Art, color: Color32, scale: f32) -> Mesh {
    // Snap once, before drawing. Rounding each edge independently broke
    // diagonals when a 24 px source was squeezed into a 14 px control.
    let physical = size * scale;
    let cell = (physical / 12.)
        .round()
        .min((physical / 10.).floor())
        .max(1.);
    let left = (center.x * scale).round() - 5. * cell;
    let top = (center.y * scale).round() - 5. * cell;
    let point = |x: usize, y: usize| {
        Pos2::new(
            (left + x as f32 * cell) / scale,
            (top + y as f32 * cell) / scale,
        )
    };
    let mut mesh = Mesh::default();
    for (y, row) in art.bitmap().iter().enumerate() {
        let mut x = 0;
        while x < row.len() {
            if row[x] != b'#' {
                x += 1;
                continue;
            }
            let start = x;
            while x < row.len() && row[x] == b'#' {
                x += 1;
            }
            mesh.add_colored_rect(Rect::from_min_max(point(start, y), point(x, y + 1)), color);
        }
    }
    mesh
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

    const ARTS: [Art; 19] = [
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
    #[test]
    fn export_icon_sheet() {
        let Some(path) = std::env::var_os("OLAUNCHER_ICON_SHEET") else {
            return;
        };
        let mut image = image::RgbImage::new(19 * 54, 8 * 54);
        for (line, scale) in [1., 1.25, 1.5, 2.].into_iter().enumerate() {
            for (mode, (bg, fg)) in [
                ([236, 244, 252], [23, 83, 159]),
                ([24, 26, 42], [216, 226, 250]),
            ]
            .into_iter()
            .enumerate()
            {
                let y = (line + mode * 4) as u32 * 54;
                for dy in 0..54 {
                    for x in 0..image.width() {
                        image.put_pixel(x, y + dy, image::Rgb(bg));
                    }
                }
                for (index, art) in ARTS.iter().enumerate() {
                    let mesh = icon_mesh(
                        Pos2::new(27. / scale, 27. / scale),
                        24.,
                        *art,
                        Color32::WHITE,
                        scale,
                    );
                    for start in (0..mesh.vertices.len()).step_by(4) {
                        let quad = &mesh.vertices[start..start + 4];
                        let rect = Rect::from_points(
                            &quad.iter().map(|v| v.pos * scale).collect::<Vec<_>>(),
                        );
                        for dy in rect.top().round() as u32..rect.bottom().round() as u32 {
                            for dx in rect.left().round() as u32..rect.right().round() as u32 {
                                image.put_pixel(index as u32 * 54 + dx, y + dy, image::Rgb(fg));
                            }
                        }
                    }
                }
            }
        }
        image.save(path).unwrap();
    }

    #[test]
    fn all_icons_remain_aligned_at_windows_scales() {
        for art in ARTS {
            let bitmap = art.bitmap();
            assert!(bitmap
                .iter()
                .flat_map(|row| row.iter())
                .all(|b| matches!(b, b'.' | b'#')));
            for scale in [1., 1.25, 1.5, 1.75, 2., 2.25, 2.5, 3.] {
                for size in [24., 36., 40.] {
                    let center = Pos2::new(50.3, 44.7);
                    let mesh = icon_mesh(center, size, art, Color32::WHITE, scale);
                    assert!(mesh.is_valid() && !mesh.vertices.is_empty());
                    for v in &mesh.vertices {
                        for n in [v.pos.x * scale, v.pos.y * scale] {
                            assert!((n - n.round()).abs() < 0.0001, "{art:?} {scale}");
                        }
                        assert!((v.pos - center).abs().max_elem() <= size * 0.5 + 0.51);
                    }
                    for start in (0..mesh.vertices.len()).step_by(4) {
                        let quad = &mesh.vertices[start..start + 4];
                        let bounds =
                            Rect::from_points(&quad.iter().map(|v| v.pos).collect::<Vec<_>>());
                        assert!(bounds.size().min_elem() * scale > 1.99, "{art:?} {scale}");
                    }
                }
            }
        }
    }
}
