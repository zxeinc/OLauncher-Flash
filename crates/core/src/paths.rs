//! Раскладка каталогов лаунчера.
//!
//! Всё, что пишет лаунчер, живёт в одном корне: настройки, аккаунты, кэш
//! метаданных, логи и игровые данные. Корень задаётся флагом `-d`, портативным
//! `portable.txt` рядом с exe или по умолчанию `%APPDATA%\OkrugaLauncher`.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Paths {
    pub root: PathBuf,
}

impl Paths {
    pub fn discover(override_dir: Option<PathBuf>) -> Result<Self> {
        let root = match override_dir {
            Some(path) => path,
            None => portable_root().unwrap_or_else(default_root),
        };
        let root = if root.is_absolute() {
            root
        } else {
            std::env::current_dir()?.join(root)
        };
        std::fs::create_dir_all(&root)
            .with_context(|| format!("не удалось создать каталог {}", root.display()))?;
        Ok(Self { root })
    }

    pub fn settings_file(&self) -> PathBuf {
        self.root.join("settings.json")
    }

    pub fn accounts_file(&self) -> PathBuf {
        self.root.join("accounts.json")
    }

    pub fn meta_dir(&self) -> PathBuf {
        self.root.join("meta")
    }

    pub fn versions_dir(&self) -> PathBuf {
        self.meta_dir().join("versions")
    }

    pub fn cache_dir(&self) -> PathBuf {
        self.meta_dir().join("cache")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.root.join("logs")
    }

    pub fn java_dir(&self) -> PathBuf {
        self.root.join("java")
    }

    pub fn default_game_dir(&self) -> PathBuf {
        self.root.join("game")
    }

    pub fn exe_dir() -> PathBuf {
        std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."))
    }

    pub fn ensure(path: &Path) -> Result<()> {
        std::fs::create_dir_all(path)
            .with_context(|| format!("не удалось создать каталог {}", path.display()))
    }
}

/// Портативный режим: `portable.txt` рядом с exe либо готовая папка `UserData`.
pub fn portable_root() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.to_path_buf();
    if dir.join("portable.txt").exists() {
        return Some(dir);
    }
    let user_data = dir.join("UserData");
    user_data.is_dir().then_some(user_data)
}

fn default_root() -> PathBuf {
    if cfg!(windows) {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("OkrugaLauncher");
        }
    }
    if let Some(data) = std::env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(data).join("okruga-launcher");
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".local/share/okruga-launcher");
    }
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("okruga-data")
}
