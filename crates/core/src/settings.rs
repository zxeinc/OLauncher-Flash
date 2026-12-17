use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Каталог игровых данных. Пусто — `<root>/game`.
    pub game_dir: Option<PathBuf>,
    /// GitHub-репозиторий для проверки обновлений лаунчера, `owner/repo`.
    pub update_repo: Option<String>,
    /// Ручной путь к java.exe/javaw.exe.
    pub java_path: Option<PathBuf>,
    pub memory_mb: u32,
    pub window_width: u32,
    pub window_height: u32,
    pub game_width: u32,
    pub game_height: u32,
    /// OAuth client id приложения Microsoft.
    pub microsoft_client_id: String,
    /// OAuth client id приложения Ely.by.
    pub ely_client_id: String,
    pub last_account: Option<String>,
    pub close_on_launch: bool,
    pub animations: bool,
    pub theme: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            game_dir: None,
            update_repo: Some("zxeinc/OLauncher-Flash".to_string()),
            java_path: None,
            memory_mb: 4096,
            window_width: 1120,
            window_height: 620,
            game_width: 1280,
            game_height: 720,
            microsoft_client_id: String::new(),
            ely_client_id: String::new(),
            last_account: None,
            close_on_launch: false,
            animations: true,
            theme: "winter".to_string(),
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        crate::files::read_json(path).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text).context("не удалось записать настройки")?;
        std::fs::rename(&tmp, path).context("не удалось заменить настройки")?;
        Ok(())
    }

    pub fn game_dir(&self, root: &Path) -> PathBuf {
        self.game_dir.clone().unwrap_or_else(|| root.join("game"))
    }

    pub fn memory_mb(&self) -> u32 {
        self.memory_mb.clamp(512, 65536)
    }
}
