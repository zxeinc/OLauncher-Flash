//! Ядро лаунчера «Округа»: не зависит от UI и умеет всё, кроме отрисовки.

pub mod assets;
pub mod auth;
pub mod catalog;
pub mod files;
pub mod hashes;
pub mod http;
pub mod instance;
pub mod java;
pub mod launch;
pub mod libraries;
pub mod loader;
pub mod manifest;
pub mod meta;
pub mod modrinth;
pub mod paths;
pub mod pipeline;
pub mod progress;
pub mod settings;
pub mod update;

use anyhow::Result;
use std::path::PathBuf;

pub use http::{FileSpec, Hash, Http};
pub use manifest::{LoaderKind, Pack, PackLoader, PackMod};
pub use meta::model::Version;
pub use paths::Paths;
pub use progress::{Progress, ProgressCallback, ProgressSnapshot};
pub use settings::Settings;

/// Точка сборки всех сервисов лаунчера.
#[derive(Clone)]
pub struct Launcher {
    pub paths: Paths,
    pub settings: Settings,
    pub http: Http,
    pub meta: meta::Metadata,
}

impl Launcher {
    /// Загружает настройки из корня и готовит HTTP/метаданные.
    pub fn new(dir: Option<PathBuf>) -> Result<Self> {
        let paths = Paths::discover(dir)?;
        let settings = Settings::load(&paths.settings_file());
        let http = Http::new()?;
        let meta = meta::Metadata::new(http.clone(), paths.meta_dir());
        Ok(Self {
            paths,
            settings,
            http,
            meta,
        })
    }

    pub fn game_dir(&self) -> PathBuf {
        self.settings.game_dir(&self.paths.root)
    }

    pub fn save_settings(&self) -> Result<()> {
        self.settings.save(&self.paths.settings_file())
    }

    /// Перечитывает настройки с диска (например, после ручного изменения).
    pub fn reload_settings(&mut self) {
        self.settings = Settings::load(&self.paths.settings_file());
    }
}
