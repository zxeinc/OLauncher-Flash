//! Инстансы: игровая папка + `instance.json`, состояние модов сборки.

use crate::build::BuildSource;
use crate::hashes::{now_secs, safe_name};
use crate::manifest::PackLoader;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InstanceKind {
    /// Старая управляемая сборка «Округа» (только совместимость).
    Managed,
    #[default]
    Personal,
    Quick,
    /// Основной профиль прямо в выбранной папке игры.
    Main,
    /// JSON-сборка.
    Build,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileMod {
    /// Slug проекта Modrinth (для отображения и повторной установки).
    pub project: String,
    pub version_id: String,
    pub name: String,
    pub filename: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    /// Прямая ссылка для `.mrpack`/JSON-модов.
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub sha512: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    /// Git blob SHA-1 файла из GitHub-репозитория модов (для проверки обновлений).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_sha1: Option<String>,
}

impl Default for ProfileMod {
    fn default() -> Self {
        Self {
            project: String::new(),
            version_id: String::new(),
            name: String::new(),
            filename: String::new(),
            enabled: true,
            url: None,
            sha512: None,
            size: None,
            git_sha1: None,
        }
    }
}

fn default_enabled() -> bool {
    true
}

/// Файл, записанный из `overrides/` `.mrpack`; хэш позволяет при обновлении
/// удалить устаревший файл, только если пользователь его не менял.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppliedOverride {
    pub path: String,
    pub sha256: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct InstanceConfig {
    pub slug: String,
    pub name: String,
    pub kind: InstanceKind,
    pub minecraft: String,
    pub loader: Option<PackLoader>,
    /// Источник JSON-сборки (для обновления).
    pub source: Option<BuildSource>,
    /// Хэш JSON-сборки.
    pub build_identity: Option<String>,
    pub created_at: u64,
    pub last_played_at: Option<u64>,
    /// Сборка полностью установлена.
    pub ready: bool,
    /// Моды профиля/сборки.
    pub mods: Vec<ProfileMod>,
    /// OptiFine `edition_release`, установленный Forge-модом поверх Forge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub optifine: Option<String>,
    /// Файлы, применённые из overrides `.mrpack` (путь + SHA-256).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub applied_overrides: Vec<AppliedOverride>,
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

    /// Основной профиль лежит прямо в выбранной папке игры.
    pub fn main(game_dir: &Path) -> Result<Self> {
        Self::open(game_dir)
    }

    pub fn has_main(game_dir: &Path) -> bool {
        game_dir.join("instance.json").is_file()
    }

    /// Открывает основной профиль или создаёт его в корне game_dir.
    pub fn ensure_main(
        game_dir: &Path,
        minecraft: &str,
        loader: Option<PackLoader>,
        name: &str,
    ) -> Result<Self> {
        std::fs::create_dir_all(game_dir)?;
        let mut instance = if Self::has_main(game_dir) {
            Self::open(game_dir)?
        } else {
            Self::create(
                game_dir,
                InstanceConfig {
                    slug: "default".to_string(),
                    name: name.to_string(),
                    kind: InstanceKind::Main,
                    minecraft: minecraft.to_string(),
                    loader: loader.clone(),
                    created_at: now_secs(),
                    ..Default::default()
                },
            )?
        };
        if instance.config.name.is_empty() {
            instance.config.name = name.to_string();
        }
        if matches!(
            instance.config.kind,
            InstanceKind::Personal | InstanceKind::Managed
        ) {
            instance.config.kind = InstanceKind::Main;
        }
        if !minecraft.is_empty() {
            instance.config.minecraft = minecraft.to_string();
        }
        if loader.is_some() {
            instance.config.loader = loader;
        }
        instance.save()?;
        Ok(instance)
    }

    /// Создаёт или открывает инстанс JSON-сборки.
    #[allow(clippy::too_many_arguments)]
    pub fn ensure_build(
        game_dir: &Path,
        name: &str,
        indicator: &str,
        minecraft: &str,
        loader: Option<PackLoader>,
        source: BuildSource,
        identity: &str,
        mods: Vec<ProfileMod>,
    ) -> Result<Self> {
        let base = format!(
            "build-{}",
            safe_name(if name.trim().is_empty() {
                indicator
            } else {
                name
            })
            .to_lowercase()
            .replace(' ', "-")
        );
        let mut slug = base.clone();
        let mut counter = 2;
        // Если папка уже существует — ищем свободный slug (кроме случая, когда
        // это та же сборка с тем же именем: тогда обновляем её).
        let mut existing = None;
        if Self::path(game_dir, &slug).join("instance.json").is_file() {
            let candidate = Self::path(game_dir, &slug);
            if let Ok(instance) = Self::open(&candidate) {
                if instance.config.kind == InstanceKind::Build
                    && (instance.config.build_identity.as_deref() == Some(identity)
                        || instance.config.source.as_ref() == Some(&source))
                {
                    existing = Some(instance);
                }
            }
        }
        if existing.is_none() {
            // Имя сборки могло измениться в JSON/репозитории: ищем прежний
            // профиль по источнику, чтобы обновить его, а не плодить дубли.
            let mut same_source = None;
            for instance in Self::list(game_dir) {
                if instance.config.kind != InstanceKind::Build
                    || instance.config.source.as_ref() != Some(&source)
                {
                    continue;
                }
                if instance.config.build_identity.as_deref() == Some(identity) {
                    existing = Some(instance);
                    break;
                }
                if same_source.is_none() {
                    same_source = Some(instance);
                }
            }
            if existing.is_none() {
                existing = same_source;
            }
        }
        if existing.is_none() {
            while Self::path(game_dir, &slug).exists() {
                slug = format!("{base}-{counter}");
                counter += 1;
                if counter > 1000 {
                    bail!("не удалось подобрать имя папки для сборки");
                }
            }
        }
        let mut instance = match existing {
            Some(mut instance) => {
                instance.config.name = name.to_string();
                instance
            }
            None => Self::create(
                Self::path(game_dir, &slug),
                InstanceConfig {
                    slug: slug.clone(),
                    name: name.to_string(),
                    kind: InstanceKind::Build,
                    minecraft: minecraft.to_string(),
                    loader: loader.clone(),
                    source: Some(source.clone()),
                    build_identity: Some(identity.to_string()),
                    created_at: now_secs(),
                    mods: mods.clone(),
                    ..Default::default()
                },
            )?,
        };
        instance.config.kind = InstanceKind::Build;
        instance.config.minecraft = minecraft.to_string();
        instance.config.loader = loader;
        instance.config.source = Some(source);
        instance.config.build_identity = Some(identity.to_string());
        instance.config.mods = mods;
        instance.save()?;
        Ok(instance)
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

    /// Все профили: основной в корне + всё из `instances/`.
    pub fn list(game_dir: &Path) -> Vec<Self> {
        let mut instances = Vec::new();
        if Self::has_main(game_dir) {
            if let Ok(instance) = Self::open(game_dir) {
                instances.push(instance);
            }
        }
        if let Ok(entries) = std::fs::read_dir(Self::instances_dir(game_dir)) {
            for entry in entries.flatten().filter(|entry| entry.path().is_dir()) {
                if let Ok(instance) = Self::open(entry.path()) {
                    if !instances
                        .iter()
                        .any(|existing| existing.dir == instance.dir)
                    {
                        instances.push(instance);
                    }
                }
            }
        }
        instances.sort_by_key(|right| std::cmp::Reverse(right.config.created_at));
        instances
    }

    pub fn touch_played(&mut self) {
        self.config.last_played_at = Some(now_secs());
        let _ = self.save();
    }

    /// Самый недавно запущенный инстанс (для баннера «Последний запуск»).
    pub fn last_played(instances: &[Instance]) -> Option<Instance> {
        instances
            .iter()
            .filter_map(|instance| {
                instance
                    .config
                    .last_played_at
                    .map(|played_at| (played_at, instance))
            })
            .max_by_key(|(played_at, _)| *played_at)
            .map(|(_, instance)| instance.clone())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_profile_lives_in_game_root() {
        let dir = std::env::temp_dir().join(format!(
            "okruga-main-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let main = Instance::ensure_main(&dir, "1.21.1", None, "Основной").unwrap();
        assert_eq!(main.dir, dir);
        assert_eq!(main.config.kind, InstanceKind::Main);
        assert!(dir.join("instance.json").is_file());
        let list = Instance::list(&dir);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].config.kind, InstanceKind::Main);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn legacy_fields_are_ignored() {
        let dir = std::env::temp_dir().join(format!(
            "okruga-legacy-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("instance.json"),
            r#"{"slug":"okruga","name":"Округа","kind":"managed","minecraft":"26.3",
                "server":"example.org","auto_connect":true,"ready":true,"mods":[]}"#,
        )
        .unwrap();
        let instance = Instance::open(&dir).unwrap();
        assert_eq!(instance.config.kind, InstanceKind::Managed);
        assert_eq!(instance.config.minecraft, "26.3");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn picks_most_recently_played_instance() {
        let make = |slug: &str, played_at: Option<u64>| Instance {
            dir: PathBuf::from(slug),
            config: InstanceConfig {
                slug: slug.to_string(),
                last_played_at: played_at,
                ..Default::default()
            },
        };
        let list = vec![
            make("old", Some(100)),
            make("never", None),
            make("new", Some(200)),
            make("middle", Some(150)),
        ];
        let last = Instance::last_played(&list).unwrap();
        assert_eq!(last.config.slug, "new");
        assert!(Instance::last_played(&[make("never", None)]).is_none());
    }

    #[test]
    fn renamed_build_reuses_profile_by_source() {
        let dir = std::env::temp_dir().join(format!(
            "okruga-build-rename-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let source = BuildSource::Github {
            owner: "o".to_string(),
            repo: "r".to_string(),
            branch: Some("main".to_string()),
            path: None,
        };
        let first = Instance::ensure_build(
            &dir,
            "Old Name",
            "GitHub",
            "26.4",
            None,
            source.clone(),
            "identity-1",
            Vec::new(),
        )
        .unwrap();
        let same = Instance::ensure_build(
            &dir,
            "Old Name",
            "GitHub",
            "26.4",
            None,
            source.clone(),
            "identity-2",
            Vec::new(),
        )
        .unwrap();
        assert_eq!(first.dir, same.dir);
        let renamed = Instance::ensure_build(
            &dir,
            "New Name",
            "GitHub",
            "25.0",
            None,
            source,
            "identity-3",
            Vec::new(),
        )
        .unwrap();
        assert_eq!(first.dir, renamed.dir);
        assert_eq!(renamed.config.slug, first.config.slug);
        assert_eq!(renamed.config.name, "New Name");
        assert_eq!(renamed.config.minecraft, "25.0");
        assert_eq!(renamed.config.build_identity.as_deref(), Some("identity-3"));
        assert_eq!(Instance::list(&dir).len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
