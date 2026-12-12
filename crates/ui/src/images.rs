//! Кэш картинок Modrinth: иконки и скриншоты грузятся в фоне и живут
//! в виде текстур egui.

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct ImageCache {
    textures: HashMap<String, TextureHandle>,
    pending: HashSet<String>,
    failed: HashSet<String>,
}

impl ImageCache {
    pub fn get(&self, url: &str) -> Option<TextureHandle> {
        self.textures.get(url).cloned()
    }

    /// Регистрирует запрос на загрузку. `true` — нужно запустить скачивание.
    pub fn request(&mut self, url: &str) -> bool {
        if url.is_empty()
            || self.textures.contains_key(url)
            || self.pending.contains(url)
            || self.failed.contains(url)
        {
            return false;
        }
        self.pending.insert(url.to_string());
        true
    }

    pub fn insert(&mut self, ctx: &egui::Context, url: &str, bytes: &[u8]) -> bool {
        self.pending.remove(url);
        match decode(bytes) {
            Some(image) => {
                let texture =
                    ctx.load_texture(format!("modrinth:{url}"), image, TextureOptions::LINEAR);
                self.textures.insert(url.to_string(), texture);
                true
            }
            None => {
                self.failed.insert(url.to_string());
                false
            }
        }
    }

    pub fn mark_failed(&mut self, url: &str) {
        self.pending.remove(url);
        self.failed.insert(url.to_string());
    }

    /// Забывает картинки, которые больше не встречаются на экране,
    /// чтобы просмотр сотен модов не копил текстуры бесконечно.
    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.textures.retain(|url, _| keep(url));
        self.failed.retain(|url| keep(url));
        self.pending.retain(|url| keep(url));
    }
}

/// Уменьшает картинку до разумного размера и переводит в RGBA.
fn decode(bytes: &[u8]) -> Option<ColorImage> {
    let image = image::load_from_memory(bytes).ok()?;
    let image = if image.width() > 320 || image.height() > 320 {
        image.thumbnail(320, 320)
    } else {
        image
    };
    let image = image.to_rgba8();
    let (width, height) = image.dimensions();
    Some(ColorImage::from_rgba_unmultiplied(
        [width as usize, height as usize],
        image.as_raw(),
    ))
}
