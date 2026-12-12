//! Сервис метаданных: манифест версий Mojang, кэш version JSON, слияние
//! `inheritsFrom` (ваниль + профиль загрузчика).

pub mod model;
pub mod rules;

pub use model::*;
pub use rules::{allowed, argument_values, Env};

use crate::http::Http;
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const VERSION_MANIFEST_URL: &str =
    "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssetIndexState {
    /// Нет version JSON — база точно не установлена.
    MissingJson,
    /// Версия не использует asset index (очень старые клиенты).
    NotRequired,
    /// Нужен `assets/indexes/<id>.json`.
    Required(String),
}

/// Состояние asset index по version JSON в `<game>/versions/<mc>/<mc>.json`.
pub fn asset_index_state(game_dir: &Path, minecraft: &str) -> AssetIndexState {
    let path = game_dir
        .join("versions")
        .join(minecraft)
        .join(format!("{minecraft}.json"));
    let Ok(bytes) = std::fs::read(&path) else {
        return AssetIndexState::MissingJson;
    };
    let Ok(version) = serde_json::from_slice::<Version>(&bytes) else {
        return AssetIndexState::MissingJson;
    };
    match version.asset_index {
        Some(index) => AssetIndexState::Required(index.id),
        None => AssetIndexState::NotRequired,
    }
}

/// Готова ли база: version JSON на месте и нужный asset index скачан.
pub fn asset_index_ready(game_dir: &Path, minecraft: &str) -> bool {
    match asset_index_state(game_dir, minecraft) {
        AssetIndexState::MissingJson => false,
        AssetIndexState::NotRequired => true,
        AssetIndexState::Required(id) => {
            let path = game_dir
                .join("assets")
                .join("indexes")
                .join(format!("{id}.json"));
            std::fs::metadata(path)
                .map(|metadata| metadata.is_file() && metadata.len() > 0)
                .unwrap_or(false)
        }
    }
}

#[derive(Clone)]
pub struct Metadata {
    http: Http,
    versions_dir: PathBuf,
    manifest_file: PathBuf,
}

impl Metadata {
    pub fn new(http: Http, meta_dir: PathBuf) -> Self {
        Self {
            http,
            versions_dir: meta_dir.join("versions"),
            manifest_file: meta_dir.join("version_manifest_v2.json"),
        }
    }

    /// Манифест версий с кэшем. Если сети нет, используется старый кэш.
    pub async fn manifest(&self, max_age: Duration) -> Result<VersionManifest> {
        if self.cache_is_fresh(max_age) {
            if let Ok(manifest) = self.read_manifest() {
                return Ok(manifest);
            }
        }
        match self
            .http
            .get_bytes(VERSION_MANIFEST_URL)
            .await
            .and_then(|bytes| serde_json::from_slice::<VersionManifest>(&bytes).map_err(Into::into))
        {
            Ok(manifest) => {
                self.write_atomic(&self.manifest_file, &serde_json::to_vec(&manifest)?)?;
                Ok(manifest)
            }
            Err(error) => self
                .read_manifest()
                .with_context(|| format!("не удалось получить список версий Minecraft: {error}")),
        }
    }

    /// Удаляет кэш манифеста, чтобы следующая загрузка пришла из сети.
    pub fn invalidate_manifest(&self) {
        let _ = std::fs::remove_file(&self.manifest_file);
    }

    /// Разрешает версию по id, рекурсивно подтягивая `inheritsFrom`.
    pub async fn resolve(&self, id: &str) -> Result<Version> {
        if !valid_id(id) {
            bail!("некорректный id версии: {id}");
        }
        let mut chain = Vec::new();
        let mut current = id.to_string();
        for _ in 0..6 {
            let version = self.load_or_fetch(&current).await?;
            let parent = version
                .inherits_from
                .clone()
                .filter(|value| !value.is_empty());
            chain.push(version);
            match parent {
                Some(parent) if valid_id(&parent) => current = parent,
                Some(parent) => bail!("некорректный inheritsFrom: {parent}"),
                None => break,
            }
        }
        if chain.len() > 5 {
            bail!("слишком длинная цепочка inheritsFrom для {id}");
        }
        chain.reverse();
        let mut iterator = chain.into_iter();
        let mut merged = iterator
            .next()
            .with_context(|| format!("версия {id} не найдена"))?;
        for child in iterator {
            merged = merge(merged, child);
        }
        Ok(merged)
    }

    /// Сохраняет профиль загрузчика (Fabric/Quilt) в кэш версий.
    pub fn save_profile(&self, version: &Version) -> Result<()> {
        if !valid_id(&version.id) {
            bail!("некорректный id профиля: {}", version.id);
        }
        std::fs::create_dir_all(&self.versions_dir)?;
        let path = self.version_file(&version.id);
        self.write_atomic(&path, &serde_json::to_vec_pretty(version)?)
    }

    /// Удаляет кэш версии (например, повреждённый).
    pub fn invalidate(&self, id: &str) {
        let _ = std::fs::remove_file(self.version_file(id));
    }

    async fn load_or_fetch(&self, id: &str) -> Result<Version> {
        let cached = self.version_file(id);
        if let Ok(bytes) = std::fs::read(&cached) {
            if let Ok(version) = serde_json::from_slice::<Version>(&bytes) {
                return Ok(version);
            }
        }
        self.fetch(id).await
    }

    async fn fetch(&self, id: &str) -> Result<Version> {
        let manifest = self.manifest(Duration::from_secs(60 * 60)).await?;
        let reference = manifest
            .versions
            .iter()
            .find(|version| version.id == id)
            .with_context(|| format!("версия {id} отсутствует в манифесте Mojang"))?;
        let bytes = self.http.get_bytes(&reference.url).await?;
        if let Some(expected) = &reference.sha1 {
            let actual = crate::hashes::sha1_hex(&bytes);
            if !actual.eq_ignore_ascii_case(expected) {
                bail!("SHA-1 метаданных {id} не совпал");
            }
        }
        let version: Version = serde_json::from_slice(&bytes)
            .with_context(|| format!("некорректный version JSON для {id}"))?;
        if !valid_id(&version.id) {
            bail!("Mojang вернул некорректный id версии");
        }
        std::fs::create_dir_all(&self.versions_dir)?;
        self.write_atomic(&self.version_file(id), &bytes)?;
        Ok(version)
    }

    fn version_file(&self, id: &str) -> PathBuf {
        self.versions_dir.join(format!("{id}.json"))
    }

    fn read_manifest(&self) -> Result<VersionManifest> {
        let bytes = std::fs::read(&self.manifest_file).context("нет кэша списка версий")?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    fn cache_is_fresh(&self, max_age: Duration) -> bool {
        let Ok(metadata) = std::fs::metadata(&self.manifest_file) else {
            return false;
        };
        let Ok(modified) = metadata.modified() else {
            return false;
        };
        SystemTime::now()
            .duration_since(modified)
            .map(|age| age < max_age)
            .unwrap_or(false)
    }

    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

/// Слияние родительской и дочерней версий. Дочерняя переопределяет основные
/// поля, библиотеки и аргументы дополняются.
pub fn merge(parent: Version, child: Version) -> Version {
    let mut libraries = parent.libraries;
    for library in child.libraries {
        if let Some(position) = libraries
            .iter()
            .position(|existing| existing.name == library.name)
        {
            libraries[position] = library;
        } else {
            libraries.push(library);
        }
    }
    let mut arguments = parent.arguments;
    arguments.game.extend(child.arguments.game);
    arguments.jvm.extend(child.arguments.jvm);

    Version {
        id: if child.id.is_empty() {
            parent.id
        } else {
            child.id
        },
        kind: pick(child.kind, parent.kind),
        main_class: pick(child.main_class, parent.main_class),
        assets: pick(child.assets, parent.assets),
        asset_index: child.asset_index.or(parent.asset_index),
        downloads: Downloads {
            client: child.downloads.client.or(parent.downloads.client),
            server: child.downloads.server.or(parent.downloads.server),
        },
        libraries,
        arguments,
        legacy_arguments: child.legacy_arguments.or(parent.legacy_arguments),
        java: child.java.or(parent.java),
        logging: child.logging.or(parent.logging),
        inherits_from: None,
        minimum_launcher_version: child
            .minimum_launcher_version
            .or(parent.minimum_launcher_version),
        release_time: child.release_time.or(parent.release_time),
    }
}

fn pick(child: String, parent: String) -> String {
    if child.is_empty() {
        parent
    } else {
        child
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "okruga-meta-{name}-{}-{}",
            std::process::id(),
            crate::hashes::now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn asset_index_requires_json_and_index_file() {
        let dir = temp_dir("assets");
        assert!(!asset_index_ready(&dir, "1.21.1"));

        let versions = dir.join("versions/1.21.1");
        std::fs::create_dir_all(&versions).unwrap();
        std::fs::write(
            versions.join("1.21.1.json"),
            br#"{"id":"1.21.1","assetIndex":{"id":"17","url":"https://example.com/17.json"}}"#,
        )
        .unwrap();
        assert!(!asset_index_ready(&dir, "1.21.1"));

        let indexes = dir.join("assets/indexes");
        std::fs::create_dir_all(&indexes).unwrap();
        std::fs::write(indexes.join("17.json"), b"{}").unwrap();
        assert!(asset_index_ready(&dir, "1.21.1"));

        std::fs::write(versions.join("1.21.1.json"), br#"{"id":"1.21.1"}"#).unwrap();
        assert!(asset_index_ready(&dir, "1.21.1"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
