use eframe::egui::Color32;
use std::cell::Cell;

pub struct Palette {
    pub id: &'static str,
    pub name: &'static str,
    pub dark: bool,
    pub bg: Color32,
    pub surface: Color32,
    pub surface_2: Color32,
    pub surface_3: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_dim: Color32,
    pub accent_ink: Color32,
    pub green: Color32,
    pub red: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const fn mix(a: Color32, b: Color32, percent: u16) -> Color32 {
    const fn channel(a: u8, b: u8, percent: u16) -> u8 {
        ((a as u16 * (100 - percent) + b as u16 * percent) / 100) as u8
    }
    Color32::from_rgb(
        channel(a.r(), b.r(), percent),
        channel(a.g(), b.g(), percent),
        channel(a.b(), b.b(), percent),
    )
}

const fn palette(id: &'static str, name: &'static str, dark: bool, colors: [u32; 4]) -> Palette {
    let [bg, surface, text, accent] = colors;
    let bg = rgb(bg);
    let surface = rgb(surface);
    let text = rgb(text);
    let accent = rgb(accent);
    let accent_ink = if dark { bg } else { Color32::WHITE };
    Palette {
        id,
        name,
        dark,
        bg,
        surface,
        surface_2: mix(surface, accent, if dark { 8 } else { 4 }),
        surface_3: mix(surface, accent, if dark { 14 } else { 8 }),
        border: mix(surface, text, 19),
        text,
        muted: mix(surface, text, 76),
        faint: mix(surface, text, 66),
        accent,
        accent_hover: mix(accent, text, 12),
        accent_dim: mix(surface, accent, if dark { 25 } else { 15 }),
        accent_ink,
        green: rgb(if dark { 0x8DD7AA } else { 0x246840 }),
        red: rgb(if dark { 0xFFA8B2 } else { 0xAB2344 }),
    }
}

pub static PALETTES: [Palette; 12] = [
    palette(
        "winter",
        "Зима",
        false,
        [0xEDF4FB, 0xFBFDFF, 0x152B46, 0x1758AC],
    ),
    palette(
        "dark",
        "Тёмная",
        true,
        [0x0C0D10, 0x16171C, 0xF5F5FB, 0xD6DBFC],
    ),
    palette(
        "sakura",
        "Сакура",
        false,
        [0xFAF2F1, 0xFFFAF8, 0x332037, 0xAA2658],
    ),
    palette(
        "pearl",
        "Жемчуг",
        false,
        [0xEFF3FA, 0xF9FBFF, 0x202B45, 0x2847B7],
    ),
    palette(
        "lilac",
        "Сирень",
        false,
        [0xF3EFFA, 0xFDFBFF, 0x32244E, 0x6743B3],
    ),
    palette(
        "matcha",
        "Матча",
        false,
        [0xEDF2E8, 0xFAFCF6, 0x253828, 0x346340],
    ),
    palette(
        "peach",
        "Персик",
        false,
        [0xFBEEE4, 0xFFF9F2, 0x422C29, 0x9E482E],
    ),
    palette(
        "night-sakura",
        "Ночная сакура",
        true,
        [0x1B1321, 0x281C30, 0xFFF0F7, 0xFFA7CC],
    ),
    palette(
        "glacier",
        "Ледник",
        true,
        [0x111728, 0x1C263C, 0xEEF4FF, 0x86EDD7],
    ),
    palette(
        "amethyst",
        "Аметист",
        true,
        [0x171427, 0x221D38, 0xF2EBFF, 0xCAB3FF],
    ),
    palette(
        "forest",
        "Лес",
        true,
        [0x101E19, 0x192B23, 0xEDF7ED, 0xA1E2A3],
    ),
    palette(
        "graphite",
        "Графит",
        true,
        [0x17191D, 0x22252B, 0xF0F2F5, 0xAFC9FF],
    ),
];

thread_local! {
    // Виджеты рисуются на потоке окна. Загрузки и ядро не используют палитру.
    static ACTIVE: Cell<&'static Palette> = const { Cell::new(&PALETTES[0]) };
}

pub fn colors() -> &'static Palette {
    ACTIVE.with(Cell::get)
}

pub fn select(id: &str) -> &'static Palette {
    let selected = PALETTES
        .iter()
        .find(|palette| palette.id == id)
        .unwrap_or(&PALETTES[0]);
    ACTIVE.with(|active| active.set(selected));
    selected
}
