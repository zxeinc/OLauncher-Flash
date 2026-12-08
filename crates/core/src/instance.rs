//! Инстансы: игровая папка + `instance.json`, состояние модов сборки.

use crate::hashes::{now_secs, safe_name};
use crate::manifest::{Pack, PackLoader};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const MANAGED_SLUG: &str = "okruga";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InstanceKind {
    #[default]
    Managed,
    Personal,
    Quick,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileMod {
    /// Slug проекта Modrinth (для отображения и повторной установки).
    pub project: String,
    pub version_id: String,
    pub name: String,
    pub filename: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct InstanceConfig {
    pub slug: String,
    pub name: String,
    pub kind: InstanceKind,
    pub minecraft: String,
    pub loader: Option<PackLoader>,
    pub revision: Option<u64>,
    pub pack_identity: Option<String>,
    pub server: Option<String>,
    pub memory_mb: Option<u32>,
    pub created_at: u64,
    pub last_played_at: Option<u64>,
    /// Автоматически подключаться к серверу при запуске.
    pub auto_connect: bool,
    /// Сборка полностью установлена.
    pub ready: bool,
    /// Моды личного профиля.
    pub mods: Vec<ProfileMod>,
}

#[derive(Clone, Debug)]
pub struct Instance {
    pub dir: PathBuf,
    pub config: InstanceConfig,
}

impl Instance {
    pub fn instances_dir(game_dir: &Path) -> PathBuf {
        game_dir.join("instances")
    }

    pub fn path(game_dir: &Path, slug: &str) -> PathBuf {
        Self::instances_dir(game_dir).join(slug)
    }

    pub fn open(dir: impl Into<PathBuf>) -> Result<Self> {
        let dir = dir.into();
        let config: InstanceConfig = crate::files::read_json(&dir.join("instance.json"))
            .with_context(|| format!("нет или повреждён instance.json в {}", dir.display()))?;
        Ok(Self { dir, config })
    }

    pub fn create(dir: impl Into<PathBuf>, config: InstanceConfig) -> Result<Self> {
        let dir = dir.into();
        std::fs::create_dir_all(&dir)?;
        let instance = Self { dir, config };
        instance.save()?;
        Ok(instance)
    }

    /// Открывает управляемую сборку или создаёт её.
    pub fn ensure_managed(game_dir: &Path, pack: &Pack) -> Result<Self> {
        let dir = Self::path(game_dir, MANAGED_SLUG);
        let mut instance = if dir.join("instance.json").is_file() {
            Self::open(&dir)?
        } else {
            Self::create(
                &dir,
                InstanceConfig {
                    slug: MANAGED_SLUG.to_string(),
                    name: "Округа".to_string(),
                    kind: InstanceKind::Managed,
                    minecraft: pack.minecraft.clone(),
                    created_at: now_secs(),
                    ..Default::default()
                },
            )?
        };
        if instance.config.name.is_empty() {
            instance.config.name = "Округа".to_string();
        }
        Ok(instance)
    }

    pub fn save(&self) -> Result<()> {
        let path = self.dir.join("instance.json");
        let text = serde_json::to_string_pretty(&self.config)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text)
            .with_context(|| format!("не удалось записать {}", path.display()))?;
        std::fs::rename(&tmp, &path)
            .with_context(|| format!("не удалось заменить {}", path.display()))?;
        Ok(())
    }

    pub fn mods_dir(&self) -> PathBuf {
        self.dir.join("mods")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.dir.join("logs")
    }

    pub fn natives_dir(&self, version: &str) -> PathBuf {
        self.dir.join("natives").join(safe_name(version))
    }

    pub fn log_file(&self) -> PathBuf {
        self.logs_dir().join("latest.log")
    }

    /// Вывод процесса Java (stdout/stderr), если игра не успела создать лог.
    pub fn launcher_log_file(&self) -> PathBuf {
        self.logs_dir().join("launcher-stdout.log")
    }

    pub fn list(game_dir: &Path) -> Vec<Self> {
        let Ok(entries) = std::fs::read_dir(Self::instances_dir(game_dir)) else {
            return Vec::new();
        };
        let mut instances: Vec<Self> = entries
            .flatten()
            .filter(|entry| entry.path().is_dir())
            .filter_map(|entry| Self::open(entry.path()).ok())
            .collect();
        instances.sort_by_key(|right| std::cmp::Reverse(right.config.created_at));
        instances
    }

    pub fn touch_played(&mut self) {
        self.config.last_played_at = Some(now_secs());
        let _ = self.save();
    }
}

/// Какими файлами в `mods/` владеет сборка. Позволяет обновлять сборку, не
/// удаляя личные моды игрока.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ModState {
    pub revision: u64,
    pub files: HashMap<String, ModRecord>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ModRecord {
    pub version_id: String,
    pub name: String,
}

impl ModState {
    pub fn load(path: &Path) -> Self {
        crate::files::read_json(path).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text).context("не удалось записать состояние модов")?;
        std::fs::rename(&tmp, path).context("не удалось заменить состояние модов")?;
        Ok(())
    }
}

/// Slug для личного профиля.
pub fn personal_slug(name: &str) -> Result<String> {
    let base = safe_name(&name.to_lowercase()).replace(' ', "-");
    if base.is_empty() {
        bail!("пустое имя профиля");
    }
    Ok(format!("personal-{base}"))
}
