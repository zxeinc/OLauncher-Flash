//! Ядро лаунчера «Округа»: не зависит от UI и умеет всё, кроме отрисовки.

pub mod assets;
pub mod auth;
pub mod build;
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

pub use build::{BuildMod, BuildSource, BuildSpec, FetchedBuild, ResolvedBuild};
pub use http::{FileSpec, Hash, Http};
pub use manifest::{LoaderKind, PackLoader};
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
        http.use_verify_cache(paths.cache_dir().join("verified.json"));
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

    /// Java хранится рядом с выбранной папкой игры, если она задана вручную;
    /// иначе — в корне лаунчера.
    pub fn java_dir(&self) -> PathBuf {
        if self.settings.game_dir.is_some() {
            self.game_dir().join(".okruga").join("java")
        } else {
            self.paths.java_dir()
        }
    }

    pub fn save_settings(&self) -> Result<()> {
        self.settings.save(&self.paths.settings_file())
    }

    /// Перечитывает настройки с диска (например, после ручного изменения).
    pub fn reload_settings(&mut self) {
        self.settings = Settings::load(&self.paths.settings_file());
    }

    /// Обновляет токен Microsoft/Ely.by, если он истёк.
    pub async fn ensure_account(
        &self,
        account: &crate::auth::Account,
    ) -> Result<crate::auth::Account> {
        if account.needs_refresh() {
            crate::auth::refresh(&self.http, account).await
        } else {
            Ok(account.clone())
        }
    }

    /// Удаляет брошенные `*.part-*` после аварийных загрузок.
    pub fn cleanup_partials(&self) -> usize {
        cleanup_partials_in(&self.game_dir(), std::time::Duration::from_secs(3600))
    }
}

pub(crate) fn cleanup_partials_in(root: &std::path::Path, min_age: std::time::Duration) -> usize {
    let mut removed = 0;
    remove_partials(root, 0, min_age, &mut removed);
    removed
}

fn remove_partials(
    dir: &std::path::Path,
    depth: usize,
    min_age: std::time::Duration,
    removed: &mut usize,
) {
    if depth > 12 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if metadata.is_dir() {
            remove_partials(&path, depth + 1, min_age, removed);
            continue;
        }
        if !metadata.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if !name.contains(".part-") {
            continue;
        }
        let old_enough = metadata
            .modified()
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .map(|age| age >= min_age)
            .unwrap_or(true);
        if old_enough && std::fs::remove_file(&path).is_ok() {
            *removed += 1;
        }
    }
}

#[cfg(test)]
mod cleanup_tests {
    use super::*;

    #[test]
    fn removes_partial_downloads_only() {
        let root = std::env::temp_dir().join(format!("okruga-cleanup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("libraries")).unwrap();
        std::fs::write(root.join("libraries/lib.jar.part-42"), b"partial").unwrap();
        std::fs::write(root.join("libraries/asset.part"), b"keep").unwrap();
        std::fs::write(root.join("libraries/keep.jar"), b"keep").unwrap();
        let removed = cleanup_partials_in(&root, std::time::Duration::ZERO);
        assert_eq!(removed, 1);
        assert!(root.join("libraries/keep.jar").is_file());
        assert!(root.join("libraries/asset.part").is_file());
        assert!(!root.join("libraries/lib.jar.part-42").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
