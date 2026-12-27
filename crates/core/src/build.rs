//! JSON-сборки: парсинг файла, источники (GitHub/URL/файл/текст) и
//! разрешение модов через Modrinth.

use crate::hashes::sha256_hex;
use crate::http::Http;
use crate::instance::ProfileMod;
use crate::manifest::{LoaderKind, PackLoader};
use crate::meta::Version;
use crate::modrinth::{ProjectInfo, Version as ModrinthVersion};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub const MAX_BUILD_BYTES: usize = 256 * 1024;
pub const MAX_BUILD_MODS: usize = 100;
/// Верхний предел скачиваемого JSON/.mrpack из сети или с диска.
const MAX_BUILD_DOWNLOAD_BYTES: u64 = 256 * 1024 * 1024;
/// Пределы распаковки `.mrpack`, чтобы чужой архив не съел память.
const MAX_INDEX_BYTES: u64 = 8 * 1024 * 1024;
const MAX_OVERRIDE_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_OVERRIDE_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
const MAX_OVERRIDE_FILES: usize = 20_000;
/// Сколько записей сборки разрешать одновременно.
const BUILD_RESOLVE_CONCURRENCY: usize = 6;

const GITHUB_API: &str = "https://api.github.com";
const RAW_GITHUB: &str = "https://raw.githubusercontent.com";

const BUILD_FILE_NAMES: &[&str] = &[
    "okruga.json",
    "build.json",
    "modpack.json",
    "pack.json",
    "launcher.json",
    "manifest.json",
];

/// Источник сборки. Хранится в instance.json, чтобы можно было обновить
/// сборку позже.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum BuildSource {
    Github {
        owner: String,
        repo: String,
        #[serde(default)]
        branch: Option<String>,
        #[serde(default)]
        path: Option<String>,
    },
    Url {
        url: String,
    },
    Local {
        path: PathBuf,
    },
    Pasted,
}

impl BuildSource {
    /// Локальная сборка с абсолютным путём: относительный путь иначе зависел бы
    /// от текущего каталога при следующем запуске лаунчера.
    pub fn local(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let joined = if path.is_absolute() {
            path
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(&path))
                .unwrap_or(path)
        };
        let path = joined
            .canonicalize()
            .ok()
            .filter(|canonical| canonical.is_file())
            .unwrap_or(joined);
        Self::Local { path }
    }

    pub fn label(&self) -> String {
        match self {
            Self::Github { owner, repo, .. } => format!("GitHub · {owner}/{repo}"),
            Self::Url { url } => url.clone(),
            Self::Local { path } => path.display().to_string(),
            Self::Pasted => "вставленный JSON".to_string(),
        }
    }

    /// Разбирает ввод пользователя: GitHub-ссылку, owner/repo или URL.
    pub fn from_input(input: &str) -> Result<Self> {
        let input = input.trim();
        if input.is_empty() {
            bail!("вставьте ссылку на репозиторий или JSON");
        }
        if input.starts_with('{') || input.starts_with('[') {
            return Ok(Self::Pasted);
        }
        if let Some(source) = parse_github(input)? {
            return Ok(source);
        }
        if input.starts_with("https://") || input.starts_with("http://") {
            return Ok(Self::Url {
                url: input.to_string(),
            });
        }
        bail!("не похоже на ссылку GitHub или https-URL")
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct BuildLoader {
    pub kind: LoaderKind,
    #[serde(default)]
    pub version: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct BuildMod {
    #[serde(default)]
    pub slug: Option<String>,
    #[serde(default, rename = "versionId", alias = "version_id")]
    pub version_id: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub sha512: Option<String>,
    #[serde(default)]
    pub filename: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    /// Git blob SHA-1 из GitHub tree (для репозиториев с jar-модами).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "gitSha1",
        alias = "git_sha1"
    )]
    pub git_sha1: Option<String>,
}

impl BuildMod {
    pub fn title(&self) -> String {
        self.name
            .clone()
            .or_else(|| self.slug.clone())
            .or_else(|| self.filename.clone())
            .or_else(|| self.version_id.clone())
            .unwrap_or_else(|| "мод".to_string())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BuildSpec {
    pub name: String,
    pub minecraft: String,
    #[serde(default)]
    pub loader: Option<BuildLoader>,
    #[serde(default)]
    pub mods: Vec<BuildMod>,
    /// Файлы `overrides/` и `client-overrides/` из `.mrpack`.
    #[serde(skip)]
    pub overrides: Vec<OverrideFile>,
    #[serde(skip)]
    pub identity: String,
}

#[derive(Clone, Debug)]
pub struct OverrideFile {
    pub path: String,
    pub bytes: Vec<u8>,
}

impl BuildSpec {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.starts_with(b"PK") {
            return Self::parse_mrpack(bytes);
        }
        let bytes = crate::files::strip_bom(bytes);
        if bytes.len() > MAX_BUILD_BYTES {
            bail!("сборка больше {} КиБ", MAX_BUILD_BYTES / 1024);
        }
        let raw: Value = serde_json::from_slice(bytes).context("сборка не является JSON")?;
        let object = raw
            .as_object()
            .context("сборка должна быть JSON-объектом")?;

        let minecraft = object
            .get("minecraft")
            .or_else(|| object.get("version"))
            .and_then(Value::as_str)
            .context("в сборке нет строки minecraft")?
            .trim()
            .to_string();
        if !valid_version(&minecraft) {
            bail!("некорректная версия Minecraft: {minecraft}");
        }

        let name = object
            .get("name")
            .or_else(|| object.get("title"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("Сборка")
            .to_string();

        let loader = parse_loader(object.get("loader"))?;
        let mods = parse_mods(object.get("mods"))?;

        let mut spec = Self {
            name,
            minecraft,
            loader,
            mods,
            overrides: Vec::new(),
            identity: String::new(),
        };
        spec.identity = sha256_hex(&spec.canonical_bytes()?);
        Ok(spec)
    }

    fn canonical_bytes(&self) -> Result<Vec<u8>> {
        let mut value = serde_json::json!({
            "name": self.name,
            "minecraft": self.minecraft,
            "loader": self.loader,
            "mods": self.mods,
        });
        if !self.overrides.is_empty() {
            use sha2::Digest;
            let mut hasher = sha2::Sha256::new();
            for file in &self.overrides {
                hasher.update((file.path.len() as u64).to_le_bytes());
                hasher.update(file.path.as_bytes());
                hasher.update((file.bytes.len() as u64).to_le_bytes());
                hasher.update(&file.bytes);
            }
            if let Some(object) = value.as_object_mut() {
                object.insert(
                    "overrides".to_string(),
                    Value::String(hex::encode(hasher.finalize())),
                );
            }
        }
        Ok(serde_json::to_vec(&value)?)
    }

    /// `.mrpack`: zip с `modrinth.index.json`.
    pub fn parse_mrpack(bytes: &[u8]) -> Result<Self> {
        use std::io::{Cursor, Read};
        let cursor = Cursor::new(bytes);
        let mut archive = zip::ZipArchive::new(cursor).context("некорректный .mrpack (zip)")?;
        let mut index = String::new();
        let entry = archive
            .by_name("modrinth.index.json")
            .context("в .mrpack нет modrinth.index.json")?;
        if entry.size() > MAX_INDEX_BYTES {
            bail!(
                "modrinth.index.json больше {} МБ",
                MAX_INDEX_BYTES / 1_048_576
            );
        }
        entry
            .take(MAX_INDEX_BYTES + 1)
            .read_to_string(&mut index)
            .context("не удалось прочитать modrinth.index.json")?;
        if index.len() as u64 > MAX_INDEX_BYTES {
            bail!(
                "modrinth.index.json больше {} МБ",
                MAX_INDEX_BYTES / 1_048_576
            );
        }
        let raw: Value =
            serde_json::from_str(&index).context("некорректный modrinth.index.json")?;
        let object = raw
            .as_object()
            .context("modrinth.index.json должен быть объектом")?;
        let minecraft = object
            .get("dependencies")
            .and_then(|value| value.get("minecraft"))
            .and_then(Value::as_str)
            .context("в .mrpack нет dependencies.minecraft")?
            .trim()
            .to_string();
        if !valid_version(&minecraft) {
            bail!("некорректная версия Minecraft: {minecraft}");
        }
        let name = object
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("Сборка")
            .to_string();
        let dependencies = object.get("dependencies").and_then(Value::as_object);
        let loader = dependencies.and_then(|deps| {
            for (key, kind) in [
                ("fabric-loader", LoaderKind::Fabric),
                ("quilt-loader", LoaderKind::Quilt),
                ("forge", LoaderKind::Forge),
                ("neoforge", LoaderKind::NeoForge),
            ] {
                if let Some(version) = deps.get(key).and_then(Value::as_str) {
                    return Some(BuildLoader {
                        kind,
                        version: Some(version.to_string()),
                    });
                }
            }
            None
        });
        let mut mods = Vec::new();
        if let Some(files) = object.get("files").and_then(Value::as_array) {
            for file in files {
                let Some(path) = file.get("path").and_then(Value::as_str) else {
                    continue;
                };
                if !path.starts_with("mods/") || !path.to_ascii_lowercase().ends_with(".jar") {
                    continue;
                }
                let env_client = file
                    .get("env")
                    .and_then(|env| env.get("client"))
                    .and_then(Value::as_str)
                    .unwrap_or("required");
                if env_client == "unsupported" {
                    continue;
                }
                let Some(url) = file
                    .get("downloads")
                    .and_then(Value::as_array)
                    .and_then(|list| list.first())
                    .and_then(Value::as_str)
                else {
                    continue;
                };
                let filename = Path::new(path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(path)
                    .to_string();
                let sha512 = file
                    .get("hashes")
                    .and_then(|hashes| hashes.get("sha512"))
                    .and_then(Value::as_str)
                    .map(str::to_string);
                mods.push(BuildMod {
                    slug: None,
                    version_id: None,
                    name: Some(filename.clone()),
                    url: Some(url.to_string()),
                    sha512,
                    filename: Some(filename),
                    size: file.get("fileSize").and_then(Value::as_u64),
                    git_sha1: None,
                });
                if mods.len() > MAX_BUILD_MODS {
                    bail!("слишком много модов в .mrpack");
                }
            }
        }
        let mut overrides = Vec::new();
        let mut override_bytes = 0u64;
        for index in 0..archive.len() {
            let Ok(entry) = archive.by_index(index) else {
                continue;
            };
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().to_string();
            let Some(relative) = name
                .strip_prefix("overrides/")
                .or_else(|| name.strip_prefix("client-overrides/"))
            else {
                continue;
            };
            let relative_path = Path::new(relative);
            if relative.is_empty()
                || relative_path.is_absolute()
                || relative_path.components().any(|component| {
                    matches!(
                        component,
                        std::path::Component::ParentDir
                            | std::path::Component::RootDir
                            | std::path::Component::Prefix(_)
                    )
                })
            {
                continue;
            }
            if overrides.len() >= MAX_OVERRIDE_FILES {
                bail!("слишком много файлов overrides в .mrpack");
            }
            if entry.size() > MAX_OVERRIDE_FILE_BYTES {
                bail!(
                    "файл {} больше {} МБ",
                    relative,
                    MAX_OVERRIDE_FILE_BYTES / 1_048_576
                );
            }
            let mut bytes = Vec::new();
            if entry
                .take(MAX_OVERRIDE_FILE_BYTES + 1)
                .read_to_end(&mut bytes)
                .is_ok()
            {
                if bytes.len() as u64 > MAX_OVERRIDE_FILE_BYTES {
                    bail!(
                        "файл {} больше {} МБ",
                        relative,
                        MAX_OVERRIDE_FILE_BYTES / 1_048_576
                    );
                }
                override_bytes = override_bytes.saturating_add(bytes.len() as u64);
                if override_bytes > MAX_OVERRIDE_TOTAL_BYTES {
                    bail!(
                        "overrides в .mrpack больше {} МБ",
                        MAX_OVERRIDE_TOTAL_BYTES / 1_048_576
                    );
                }
                overrides.push(OverrideFile {
                    path: relative.to_string(),
                    bytes,
                });
            }
        }
        let mut spec = Self {
            name,
            minecraft,
            loader,
            mods,
            overrides,
            identity: String::new(),
        };
        spec.identity = sha256_hex(&spec.canonical_bytes()?);
        Ok(spec)
    }

    pub fn mod_slugs(&self) -> impl Iterator<Item = &str> {
        self.mods.iter().filter_map(|entry| entry.slug.as_deref())
    }
}

fn parse_loader(value: Option<&Value>) -> Result<Option<BuildLoader>> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    if let Some(text) = value.as_str() {
        let kind =
            LoaderKind::parse(text).with_context(|| format!("неизвестный загрузчик: {text}"))?;
        return Ok(Some(BuildLoader {
            kind,
            version: None,
        }));
    }
    let object = value
        .as_object()
        .context("loader должен быть строкой или объектом")?;
    let kind_text = object
        .get("type")
        .or_else(|| object.get("kind"))
        .and_then(Value::as_str)
        .context("у загрузчика нет type")?;
    let kind = LoaderKind::parse(kind_text)
        .with_context(|| format!("неизвестный загрузчик: {kind_text}"))?;
    let version = object
        .get("version")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    if let Some(version) = &version {
        if !valid_version(version) {
            bail!("некорректная версия загрузчика: {version}");
        }
    }
    Ok(Some(BuildLoader { kind, version }))
}

fn parse_mods(value: Option<&Value>) -> Result<Vec<BuildMod>> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let array = value.as_array().context("mods должен быть массивом")?;
    if array.len() > MAX_BUILD_MODS {
        bail!("слишком много модов в сборке");
    }
    let mut mods = Vec::with_capacity(array.len());
    for (index, item) in array.iter().enumerate() {
        if let Some(text) = item.as_str() {
            let slug = text.trim();
            validate_slug(slug).with_context(|| format!("мод #{}", index + 1))?;
            mods.push(BuildMod {
                slug: Some(slug.to_string()),
                version_id: None,
                name: None,
                url: None,
                sha512: None,
                filename: None,
                size: None,
                git_sha1: None,
            });
            continue;
        }
        let object = item
            .as_object()
            .with_context(|| format!("мод #{} должен быть строкой или объектом", index + 1))?;
        let slug = object
            .get("slug")
            .or_else(|| object.get("project"))
            .or_else(|| object.get("id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        if let Some(slug) = &slug {
            validate_slug(slug).with_context(|| format!("мод #{}", index + 1))?;
        }
        let version_id = object
            .get("versionId")
            .or_else(|| object.get("version_id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        if let Some(version_id) = &version_id {
            validate_version_id(version_id).with_context(|| format!("мод #{}", index + 1))?;
        }
        let name = object
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let url = object
            .get("url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        if let Some(url) = &url {
            if !(url.starts_with("https://") || url.starts_with("http://")) {
                bail!("мод #{}: URL должен начинаться с https://", index + 1);
            }
        }
        let sha512 = object
            .get("sha512")
            .and_then(Value::as_str)
            .map(str::trim)
            .map(str::to_string);
        if let Some(hash) = &sha512 {
            if hash.len() != 128 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
                bail!("мод #{}: некорректный sha512", index + 1);
            }
        }
        let git_sha1 = object
            .get("gitSha1")
            .or_else(|| object.get("git_sha1"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| value.to_ascii_lowercase());
        if let Some(hash) = &git_sha1 {
            if hash.len() != 40 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
                bail!("мод #{}: некорректный gitSha1", index + 1);
            }
        }
        let filename = object
            .get("filename")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        if slug.is_none() && version_id.is_none() && url.is_none() {
            bail!("мод #{}: нужен slug, versionId или url", index + 1);
        }
        if url.is_some() && filename.is_none() && name.is_none() {
            bail!("мод #{}: для url нужен filename", index + 1);
        }
        mods.push(BuildMod {
            slug,
            version_id,
            name,
            url,
            sha512,
            filename,
            size: object.get("size").and_then(Value::as_u64),
            git_sha1,
        });
    }
    Ok(mods)
}

pub fn valid_version(value: &str) -> bool {
    let count = value.chars().count();
    (1..=80).contains(&count)
        && value
            .chars()
            .next()
            .map(|c| c.is_ascii_alphanumeric())
            .unwrap_or(false)
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
}

fn validate_slug(value: &str) -> Result<()> {
    if value.is_empty()
        || value.len() > 64
        || !value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        bail!("некорректный slug Modrinth: {value}");
    }
    Ok(())
}

fn validate_version_id(value: &str) -> Result<()> {
    if value.is_empty() || value.len() > 64 || !value.chars().all(|c| c.is_ascii_alphanumeric()) {
        bail!("некорректный versionId Modrinth: {value}");
    }
    Ok(())
}

fn validate_mod_filename(value: &str) -> Result<()> {
    let path = Path::new(value);
    if path.file_name().and_then(|name| name.to_str()) != Some(value)
        || !value.to_ascii_lowercase().ends_with(".jar")
    {
        bail!("некорректное имя файла мода: {value}");
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct FetchedBuild {
    pub spec: BuildSpec,
    pub source: BuildSource,
    /// Путь внутри репозитория, если это GitHub.
    pub path: Option<String>,
    /// Другие json-файлы в репозитории (для предупреждения/выбора).
    pub alternatives: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct ResolvedBuild {
    pub spec: BuildSpec,
    pub version: Version,
    pub loader: Option<PackLoader>,
    pub mods: Vec<ProfileMod>,
    pub warnings: Vec<String>,
}

fn mod_info(version: &ModrinthVersion, infos: &HashMap<String, ProjectInfo>) -> ProjectInfo {
    infos
        .get(&version.project_id)
        .cloned()
        .unwrap_or(ProjectInfo {
            slug: version.project_id.clone(),
            title: version.name.clone(),
        })
}

async fn resolve_build_mod(
    http: &Http,
    entry: &BuildMod,
    minecraft: &str,
    kind: LoaderKind,
    root_versions: &HashMap<String, ModrinthVersion>,
    slug_versions: &HashMap<String, ModrinthVersion>,
    infos: &HashMap<String, ProjectInfo>,
) -> Result<Vec<ProfileMod>> {
    if let Some(url) = &entry.url {
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            bail!("URL мода должен начинаться с https://: {url}");
        }
        let filename = entry
            .filename
            .clone()
            .or_else(|| {
                url.rsplit('/')
                    .next()
                    .map(|value| value.split('?').next().unwrap_or(value).to_string())
                    .filter(|value| !value.is_empty())
            })
            .or_else(|| entry.name.clone())
            .context("у мода без ссылки нет имени файла")?;
        validate_mod_filename(&filename)?;
        return Ok(vec![ProfileMod {
            project: String::new(),
            version_id: String::new(),
            name: entry.title(),
            filename,
            enabled: true,
            url: Some(url.clone()),
            sha512: entry.sha512.clone(),
            size: entry.size,
            git_sha1: entry.git_sha1.clone(),
        }]);
    }
    if let Some(version_id) = &entry.version_id {
        let Some(remote) = root_versions.get(version_id) else {
            bail!("Modrinth: версия {version_id} не найдена");
        };
        if !remote.game_versions.is_empty()
            && !remote.game_versions.iter().any(|value| value == minecraft)
        {
            bail!(
                "мод «{}» не поддерживает Minecraft {}",
                entry.title(),
                minecraft
            );
        }
        if !remote.loaders.is_empty() && !remote.loaders.iter().any(|loader| kind.accepts(loader)) {
            bail!("мод «{}» не поддерживает {}", entry.title(), kind.label());
        }
        return crate::modrinth::resolve_loaded(
            http,
            remote.clone(),
            mod_info(remote, infos),
            minecraft,
            Some(kind),
        )
        .await;
    }
    if let Some(slug) = &entry.slug {
        let Some(remote) = slug_versions.get(slug) else {
            bail!("Modrinth: у {slug} нет подходящей версии");
        };
        return crate::modrinth::resolve_loaded(
            http,
            remote.clone(),
            mod_info(remote, infos),
            minecraft,
            Some(kind),
        )
        .await;
    }
    bail!("у мода «{}» нет ни slug, ни versionId", entry.title())
}

/// Собирает результаты параллельного разрешения в исходном порядке,
/// убирая повторы по проекту/версии/файлу.
fn merge_build_mod_groups(
    mut groups: Vec<(usize, Result<Vec<ProfileMod>>)>,
) -> Result<Vec<ProfileMod>> {
    groups.sort_by_key(|(index, _)| *index);
    let mut mods = Vec::new();
    let mut seen = HashSet::new();
    for (_, group) in groups {
        for profile_mod in group? {
            // Один проект — одна версия; первый по порядку сборки побеждает.
            // Прямые URL без проекта различаем по файлу.
            let key = if profile_mod.project.trim().is_empty() {
                format!("file:{}|{}", profile_mod.filename, profile_mod.version_id)
            } else {
                format!("project:{}", profile_mod.project.to_lowercase())
            };
            if seen.insert(key) {
                mods.push(profile_mod);
                if mods.len() > MAX_BUILD_MODS {
                    bail!("слишком много модов в сборке");
                }
            }
        }
    }
    Ok(mods)
}

impl crate::Launcher {
    /// Разбирает сборку из источника.
    pub async fn fetch_build(&self, source: &BuildSource) -> Result<FetchedBuild> {
        match source {
            BuildSource::Github {
                owner,
                repo,
                branch,
                path,
            } => {
                self.fetch_github(owner, repo, branch.as_deref(), path.as_deref())
                    .await
            }
            BuildSource::Url { url } => {
                if !(url.starts_with("https://") || url.starts_with("http://")) {
                    bail!("ссылка на JSON должна начинаться с https://");
                }
                let bytes = self
                    .http
                    .get_bytes_limited(url, MAX_BUILD_DOWNLOAD_BYTES)
                    .await?;
                let spec = BuildSpec::parse(&bytes).with_context(|| format!("сборка {url}"))?;
                Ok(FetchedBuild {
                    spec,
                    source: source.clone(),
                    path: None,
                    alternatives: Vec::new(),
                })
            }
            BuildSource::Local { path } => {
                if let Ok(metadata) = std::fs::metadata(path) {
                    if metadata.len() > MAX_BUILD_DOWNLOAD_BYTES {
                        bail!(
                            "файл {} больше {} МБ",
                            path.display(),
                            MAX_BUILD_DOWNLOAD_BYTES / 1_048_576
                        );
                    }
                }
                let bytes = std::fs::read(path)
                    .with_context(|| format!("не удалось прочитать {}", path.display()))?;
                let spec = BuildSpec::parse(&bytes)
                    .with_context(|| format!("сборка {}", path.display()))?;
                Ok(FetchedBuild {
                    spec,
                    source: source.clone(),
                    path: None,
                    alternatives: Vec::new(),
                })
            }
            BuildSource::Pasted => bail!("для вставленного JSON используйте разбор текста"),
        }
    }

    pub fn parse_build_text(text: &str) -> Result<FetchedBuild> {
        let spec = BuildSpec::parse(text.as_bytes()).context("сборка из текста")?;
        Ok(FetchedBuild {
            spec,
            source: BuildSource::Pasted,
            path: None,
            alternatives: Vec::new(),
        })
    }

    fn github_cache_file(&self, url: &str) -> PathBuf {
        let hash = sha256_hex(url.as_bytes());
        self.paths
            .cache_dir()
            .join(format!("github-{}.json", &hash[..24]))
    }

    async fn fetch_github(
        &self,
        owner: &str,
        repo: &str,
        branch: Option<&str>,
        preferred_path: Option<&str>,
    ) -> Result<FetchedBuild> {
        // Сохраняем в источнике только явно указанную ветку: если её не было,
        // при следующей проверке снова спросим default_branch (через ETag-кэш),
        // чтобы смена ветки по умолчанию не осталась незамеченной.
        let explicit_branch = branch
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let branch = match explicit_branch.clone() {
            Some(branch) => branch,
            None => {
                let repo_url = format!("{GITHUB_API}/repos/{owner}/{repo}");
                let repo_json: Value = self
                    .http
                    .get_json_cached(&repo_url, &self.github_cache_file(&repo_url))
                    .await
                    .with_context(|| {
                        format!("GitHub: не удалось получить сведения о {owner}/{repo}")
                    })?;
                repo_json
                    .get("default_branch")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| "main".to_string())
            }
        };

        let tree_url = format!(
            "{GITHUB_API}/repos/{owner}/{repo}/git/trees/{}?recursive=1",
            encode(branch.trim())
        );
        let tree: Value = self
            .http
            .get_json_cached(&tree_url, &self.github_cache_file(&tree_url))
            .await
            .with_context(|| format!("GitHub: не удалось получить файлы ветки {branch}"))?;

        let items = tree
            .get("tree")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut all_json = Vec::new();
        for item in &items {
            if item.get("type").and_then(Value::as_str) != Some("blob") {
                continue;
            }
            let Some(path) = item.get("path").and_then(Value::as_str) else {
                continue;
            };
            if !(path.to_ascii_lowercase().ends_with(".json")
                || path.to_ascii_lowercase().ends_with(".mrpack"))
                || ignored_json_path(path)
            {
                continue;
            }
            all_json.push(path.to_string());
        }

        let chosen = if let Some(preferred) = preferred_path {
            if !all_json.iter().any(|path| path == preferred) {
                bail!("в репозитории нет файла {preferred}");
            }
            preferred.to_string()
        } else if let Some(chosen) = choose_build_file(&all_json) {
            chosen
        } else {
            // В репозитории нет build JSON — считаем, что это набор .jar-модов.
            let mut fetched = self
                .fetch_github_mod_repo(owner, repo, &branch, &items)
                .await?;
            set_stored_branch(&mut fetched, &explicit_branch);
            return Ok(fetched);
        };

        let contents_url = format!(
            "{GITHUB_API}/repos/{owner}/{repo}/contents/{}?ref={}",
            encode_path(&chosen),
            encode(branch.trim())
        );
        let contents: Value = self
            .http
            .get_json_cached(&contents_url, &self.github_cache_file(&contents_url))
            .await
            .with_context(|| format!("GitHub: не удалось прочитать {chosen}"))?;
        let download_url = contents
            .get("download_url")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| {
                format!(
                    "{RAW_GITHUB}/{owner}/{repo}/{}/{}",
                    branch.trim(),
                    encode_path(&chosen)
                )
            });
        let bytes = self
            .http
            .get_bytes_limited(&download_url, MAX_BUILD_DOWNLOAD_BYTES)
            .await?;
        let spec = match BuildSpec::parse(&bytes) {
            Ok(spec) => spec,
            Err(error) => {
                // Если выбран случайный (не build) JSON в репозитории с jar-модами,
                // пробуем собрать сборку из jar вместо ошибки парсинга.
                if !is_explicit_build_file(&chosen) {
                    if let Ok(mut fetched) = self
                        .fetch_github_mod_repo(owner, repo, &branch, &items)
                        .await
                    {
                        set_stored_branch(&mut fetched, &explicit_branch);
                        return Ok(fetched);
                    }
                }
                return Err(error).with_context(|| format!("сборка {owner}/{repo}/{chosen}"));
            }
        };
        let alternatives = all_json
            .into_iter()
            .filter(|path| path != &chosen)
            .take(12)
            .collect();
        Ok(FetchedBuild {
            spec,
            source: BuildSource::Github {
                owner: owner.to_string(),
                repo: repo.to_string(),
                branch: explicit_branch,
                path: Some(chosen.clone()),
            },
            path: Some(chosen),
            alternatives,
        })
    }

    /// Репозиторий без build JSON: все `.jar` из дерева считаются модами.
    /// `git_sha1` из tree API позволяет при следующих запусках понять, какие
    /// файлы изменились, и перекачать только их.
    async fn fetch_github_mod_repo(
        &self,
        owner: &str,
        repo: &str,
        branch: &str,
        items: &[Value],
    ) -> Result<FetchedBuild> {
        let mut jars: Vec<(String, String, u64)> = Vec::new();
        for item in items {
            if item.get("type").and_then(Value::as_str) != Some("blob") {
                continue;
            }
            let Some(path) = item.get("path").and_then(Value::as_str) else {
                continue;
            };
            let lower = path.to_ascii_lowercase();
            if !lower.ends_with(".jar")
                || lower.ends_with("-sources.jar")
                || lower.ends_with("-javadoc.jar")
                || ignored_mod_repo_path(&lower)
            {
                continue;
            }
            let Some(sha) = item.get("sha").and_then(Value::as_str) else {
                continue;
            };
            if sha.len() != 40 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
                continue;
            }
            let size = item.get("size").and_then(Value::as_u64).unwrap_or(0);
            jars.push((path.to_string(), sha.to_ascii_lowercase(), size));
        }
        if jars.is_empty() {
            bail!("в {owner}/{repo} не найден JSON сборки и нет .jar-модов");
        }
        if jars.len() > MAX_BUILD_MODS {
            bail!(
                "в {owner}/{repo} слишком много .jar-модов: {} (максимум {MAX_BUILD_MODS})",
                jars.len()
            );
        }
        jars.sort_by(|a, b| a.0.cmp(&b.0));

        let mut names = Vec::with_capacity(jars.len());
        let mut seen_filenames = HashSet::new();
        let mut mods = Vec::with_capacity(jars.len());
        for (path, sha, size) in jars {
            let filename = path.rsplit('/').next().unwrap_or(&path).to_string();
            validate_mod_filename(&filename)?;
            if !seen_filenames.insert(filename.to_ascii_lowercase()) {
                bail!("в {owner}/{repo} два .jar с одинаковым именем: {filename}");
            }
            let url = format!(
                "{RAW_GITHUB}/{owner}/{repo}/{}/{}",
                branch.trim(),
                encode_path(&path)
            );
            names.push(filename.clone());
            mods.push(BuildMod {
                slug: None,
                version_id: None,
                name: Some(filename.clone()),
                url: Some(url),
                sha512: None,
                filename: Some(filename),
                size: if size > 0 { Some(size) } else { None },
                git_sha1: Some(sha),
            });
        }

        let kind = infer_loader_from_jar_names(&names);
        let minecraft = self.infer_minecraft_from_jar_names(&names).await;
        let mut spec = BuildSpec {
            name: repo.to_string(),
            minecraft,
            loader: Some(BuildLoader {
                kind,
                version: None,
            }),
            mods,
            overrides: Vec::new(),
            identity: String::new(),
        };
        spec.identity = sha256_hex(&spec.canonical_bytes()?);
        Ok(FetchedBuild {
            spec,
            source: BuildSource::Github {
                owner: owner.to_string(),
                repo: repo.to_string(),
                branch: Some(branch.to_string()),
                path: None,
            },
            path: None,
            alternatives: Vec::new(),
        })
    }

    async fn infer_minecraft_from_jar_names(&self, names: &[String]) -> String {
        match self
            .meta
            .manifest(std::time::Duration::from_secs(60 * 60))
            .await
        {
            Ok(manifest) => {
                if let Some(version) = infer_minecraft_from_manifest(names, &manifest.versions) {
                    return version;
                }
            }
            Err(error) => {
                log::warn!("не удалось получить список версий Minecraft: {error:#}");
            }
        }
        infer_minecraft_heuristic(names).unwrap_or_else(|| "26.4".to_string())
    }

    /// Разрешает моды, загрузчик и версию Minecraft до установки.
    pub async fn resolve_build(&self, spec: &BuildSpec) -> Result<ResolvedBuild> {
        let mut warnings = Vec::new();
        let mut kind = spec.loader.as_ref().map(|loader| loader.kind);
        if kind.is_none() && !spec.mods.is_empty() {
            kind = Some(self.infer_loader(spec).await?);
            warnings.push(format!(
                "Загрузчик в JSON не указан — определён как {}",
                kind.map(|value| value.label()).unwrap_or("Fabric")
            ));
        }
        if let Some(kind) = kind {
            if !kind.is_supported() {
                bail!(
                    "{} пока не поддерживается: используйте Fabric или Quilt",
                    kind.label()
                );
            }
        }
        let version = spec
            .loader
            .as_ref()
            .and_then(|loader| loader.version.clone());
        let version_spec = crate::catalog::VersionSpec::new(spec.minecraft.clone(), kind);
        let resolved = self.resolve_spec(&version_spec, version.as_deref()).await?;
        if spec.mods.is_empty() {
            return Ok(ResolvedBuild {
                spec: spec.clone(),
                version: resolved.version,
                loader: resolved.loader,
                mods: Vec::new(),
                warnings,
            });
        }
        let Some(kind) = kind else {
            bail!("в сборке есть моды, но не указан загрузчик");
        };

        let http = self.http.clone();
        let minecraft = spec.minecraft.clone();
        let mut seen_ids = HashSet::new();
        let root_ids: Vec<String> = spec
            .mods
            .iter()
            .filter_map(|entry| entry.version_id.clone())
            .filter(|id| seen_ids.insert(id.clone()))
            .collect();
        let root_versions = if root_ids.is_empty() {
            HashMap::new()
        } else {
            crate::modrinth::fetch_many(&http, &root_ids).await?
        };

        let mut seen_slugs = HashSet::new();
        let slug_ids: Vec<String> = spec
            .mods
            .iter()
            .filter_map(|entry| entry.slug.clone())
            .filter(|slug| seen_slugs.insert(slug.clone()))
            .collect();
        let mut slug_versions: HashMap<String, ModrinthVersion> = HashMap::new();
        for chunk in slug_ids.chunks(BUILD_RESOLVE_CONCURRENCY) {
            let futures = chunk.iter().map(|slug| {
                let http = http.clone();
                let minecraft = minecraft.clone();
                let slug = slug.clone();
                async move {
                    let result =
                        crate::modrinth::select_slug_version(&http, &slug, &minecraft, Some(kind))
                            .await;
                    (slug, result)
                }
            });
            for (slug, result) in futures_util::future::join_all(futures).await {
                let version = result.with_context(|| format!("Modrinth: slug {slug}"))?;
                slug_versions.insert(slug, version);
            }
        }

        let project_ids: Vec<String> = root_versions
            .values()
            .chain(slug_versions.values())
            .map(|version| version.project_id.clone())
            .filter(|id| !id.is_empty())
            .collect();
        let infos = crate::modrinth::project_info_many(&http, &project_ids).await;

        let mut groups = Vec::new();
        for (offset, chunk) in spec.mods.chunks(BUILD_RESOLVE_CONCURRENCY).enumerate() {
            let futures = chunk.iter().enumerate().map(|(index, entry)| {
                let index = offset * BUILD_RESOLVE_CONCURRENCY + index;
                let entry = entry.clone();
                let http = http.clone();
                let minecraft = minecraft.clone();
                let root_versions = &root_versions;
                let slug_versions = &slug_versions;
                let infos = &infos;
                async move {
                    (
                        index,
                        resolve_build_mod(
                            &http,
                            &entry,
                            &minecraft,
                            kind,
                            root_versions,
                            slug_versions,
                            infos,
                        )
                        .await,
                    )
                }
            });
            let mut results = futures_util::future::join_all(futures).await;
            groups.append(&mut results);
        }
        let mods = merge_build_mod_groups(groups)?;

        Ok(ResolvedBuild {
            spec: spec.clone(),
            version: resolved.version,
            loader: resolved.loader,
            mods,
            warnings,
        })
    }

    async fn infer_loader(&self, spec: &BuildSpec) -> Result<LoaderKind> {
        if spec.mods.is_empty() {
            bail!("в сборке нет модов");
        }
        let mut sets = Vec::new();
        for entry in &spec.mods {
            let loaders = if let Some(version_id) = &entry.version_id {
                crate::modrinth::fetch(&self.http, version_id)
                    .await?
                    .loaders
            } else if let Some(slug) = &entry.slug {
                let project: Value = self
                    .http
                    .get_json(&format!("https://api.modrinth.com/v2/project/{slug}"))
                    .await
                    .with_context(|| format!("Modrinth: проект {slug} не найден"))?;
                project
                    .get("loaders")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            if loaders.is_empty() {
                // Не все проекты отдают loaders; не делаем вывод по одному моду.
                continue;
            }
            sets.push(
                loaders
                    .into_iter()
                    .map(|value| value.to_ascii_lowercase())
                    .collect::<HashSet<_>>(),
            );
        }
        if sets.is_empty() {
            return Ok(LoaderKind::Fabric);
        }
        let mut any_fabric = false;
        let mut any_quilt = false;
        let mut any_forge = false;
        let mut any_neoforge = false;
        for set in sets {
            if set.contains("fabric") {
                any_fabric = true;
            }
            if set.contains("quilt") {
                any_quilt = true;
            }
            if set.contains("forge") {
                any_forge = true;
            }
            if set.contains("neoforge") {
                any_neoforge = true;
            }
        }
        if any_fabric {
            Ok(LoaderKind::Fabric)
        } else if any_quilt {
            Ok(LoaderKind::Quilt)
        } else if any_neoforge {
            Ok(LoaderKind::NeoForge)
        } else if any_forge {
            Ok(LoaderKind::Forge)
        } else {
            bail!(
                "не удалось определить загрузчик: укажите fabric, quilt, forge или neoforge в JSON"
            )
        }
    }
}

fn is_explicit_build_file(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".mrpack") {
        return true;
    }
    let name = Path::new(path)
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or(path);
    BUILD_FILE_NAMES
        .iter()
        .any(|candidate| name.eq_ignore_ascii_case(candidate))
}

fn set_stored_branch(fetched: &mut FetchedBuild, explicit_branch: &Option<String>) {
    if explicit_branch.is_none() {
        if let BuildSource::Github { branch, .. } = &mut fetched.source {
            *branch = None;
        }
    }
}

fn choose_build_file(files: &[String]) -> Option<String> {
    for name in BUILD_FILE_NAMES {
        if let Some(path) = files.iter().find(|path| path.eq_ignore_ascii_case(name)) {
            return Some(path.clone());
        }
    }
    for name in BUILD_FILE_NAMES {
        if let Some(path) = files.iter().find(|path| {
            path.rsplit('/')
                .next()
                .map(|value| value.eq_ignore_ascii_case(name))
                .unwrap_or(false)
        }) {
            return Some(path.clone());
        }
    }
    if files.len() == 1 {
        return files.first().cloned();
    }
    // Если имён из списка нет, берём первый JSON и показываем остальные как
    // альтернативы. Точный файл можно указать через /tree/<branch>/<path>.
    files.first().cloned()
}

fn ignored_json_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.starts_with(".github/")
        || lower.starts_with("node_modules/")
        || lower.ends_with("package.json")
        || lower.ends_with("package-lock.json")
        || lower.ends_with("tsconfig.json")
        || lower.contains("/tsconfig.")
}

fn ignored_mod_repo_path(lower: &str) -> bool {
    lower.starts_with(".github/")
        || lower.starts_with(".git/")
        || lower.starts_with("node_modules/")
        || lower.starts_with("gradle/")
        || lower.starts_with("src/")
        || lower.starts_with("build/")
        || lower.starts_with("target/")
        || lower.contains("/src/")
        || lower.contains("/build/")
        || lower.contains("/target/")
}

/// Загрузчик по именам jar в репозитории; по умолчанию Fabric.
fn infer_loader_from_jar_names(names: &[String]) -> LoaderKind {
    let mut neoforge = 0usize;
    let mut forge = 0usize;
    let mut quilt = 0usize;
    let mut fabric = 0usize;
    for name in names {
        let lower = name.to_ascii_lowercase();
        if lower.contains("neoforge") {
            neoforge += 1;
        } else if lower.contains("forge") {
            forge += 1;
        }
        if lower.contains("quilt") {
            quilt += 1;
        }
        if lower.contains("fabric") {
            fabric += 1;
        }
    }
    let mut best = (0usize, LoaderKind::Fabric);
    for (count, kind) in [
        (neoforge, LoaderKind::NeoForge),
        (forge, LoaderKind::Forge),
        (quilt, LoaderKind::Quilt),
        (fabric, LoaderKind::Fabric),
    ] {
        if count > best.0 {
            best = (count, kind);
        }
    }
    best.1
}

fn version_boundary(text: &str, start: usize, end: usize) -> bool {
    let ok_before = match text[..start].chars().next_back() {
        None => true,
        // `mc.26.4` допустимо, а `1.26.4` — версия мода, не Minecraft.
        Some('.') => text[..start - 1]
            .chars()
            .next_back()
            .map(|c| !c.is_ascii_digit())
            .unwrap_or(true),
        Some(c) => !c.is_ascii_digit(),
    };
    let ok_after = text[end..]
        .chars()
        .next()
        .map(|c| !c.is_ascii_digit())
        .unwrap_or(true);
    ok_before && ok_after
}

/// Ищет в именах jar версии Minecraft из манифеста Mojang. Более длинные
/// версии (`1.21.1`) проверяются раньше коротких (`1.21`), чтобы не считать
/// одно вхождение дважды; при равенстве побеждает более частая и свежая.
fn infer_minecraft_from_manifest(
    names: &[String],
    versions: &[crate::meta::VersionRef],
) -> Option<String> {
    if names.is_empty() || versions.is_empty() {
        return None;
    }
    let mut candidates: Vec<(String, bool, usize)> = versions
        .iter()
        .enumerate()
        .filter_map(|(index, version)| {
            let id = version.id.trim().to_ascii_lowercase();
            if id.len() < 2 {
                return None;
            }
            Some((id, version.kind == "release", index))
        })
        .collect();
    if candidates.is_empty() {
        return None;
    }
    candidates.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then(a.2.cmp(&b.2)));

    // id -> (вес, release, позиция в манифесте)
    let mut counts: HashMap<String, (usize, bool, usize)> = HashMap::new();
    for name in names {
        let lower = name.to_ascii_lowercase();
        let mut ranges: Vec<(usize, usize)> = Vec::new();
        for (id, release, index) in &candidates {
            let mut from = 0usize;
            while let Some(offset) = lower[from..].find(id) {
                let start = from + offset;
                let end = start + id.len();
                from = end;
                if ranges
                    .iter()
                    .any(|(left, right)| start < *right && end > *left)
                {
                    continue;
                }
                if !version_boundary(&lower, start, end) {
                    continue;
                }
                ranges.push((start, end));
                let prefix = &lower[..start];
                let weight =
                    if prefix.ends_with("mc") || prefix.ends_with("mc.") || prefix.ends_with('+') {
                        2
                    } else {
                        1
                    };
                let entry = counts.entry(id.clone()).or_insert((0, *release, *index));
                entry.0 += weight;
                break;
            }
        }
    }
    if counts.is_empty() {
        return None;
    }
    let has_release = counts
        .values()
        .any(|(weight, release, _)| *release && *weight > 0);
    counts
        .into_iter()
        .filter(|(_, (_, release, _))| !has_release || *release)
        .max_by(|a, b| a.1 .0.cmp(&b.1 .0).then_with(|| b.1 .2.cmp(&a.1 .2)))
        .map(|(id, _)| id)
}

/// Запасной вариант без манифеста: самое частое в именах число вида `X.Y…`.
fn infer_minecraft_heuristic(names: &[String]) -> Option<String> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for name in names {
        let lower = name.to_ascii_lowercase();
        let bytes = lower.as_bytes();
        let mut index = 0usize;
        while index < bytes.len() {
            if !bytes[index].is_ascii_digit() {
                index += 1;
                continue;
            }
            let start = index;
            while index < bytes.len() && (bytes[index].is_ascii_digit() || bytes[index] == b'.') {
                index += 1;
            }
            let token = lower[start..index].trim_matches('.');
            if token.contains('.')
                && token
                    .split('.')
                    .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
            {
                *counts.entry(token.to_string()).or_default() += 1;
            }
        }
    }
    counts
        .into_iter()
        .filter(|(_, count)| *count >= 2)
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)))
        .map(|(token, _)| token)
}

fn parse_github(input: &str) -> Result<Option<BuildSource>> {
    let input = input.trim();
    // Ссылки из адресной строки GitHub часто содержат ?tab=readme-ov-file
    // или #readme — они не относятся к пути в репозитории.
    let cleaned = input.split(['?', '#']).next().unwrap_or(input);
    let mut text = cleaned.trim_end_matches('/').to_string();
    let original = text.clone();
    if let Some(rest) = text.strip_prefix("https://") {
        text = rest.to_string();
    } else if let Some(rest) = text.strip_prefix("http://") {
        text = rest.to_string();
    }
    if original.contains("://") {
        let host = text.split('/').next().unwrap_or("");
        if host != "github.com" && host != "www.github.com" {
            return Ok(None);
        }
    }
    if let Some(rest) = text.strip_prefix("www.") {
        text = rest.to_string();
    }
    if let Some(rest) = text.strip_prefix("github.com/") {
        text = rest.to_string();
    }
    let parts: Vec<&str> = text.split('/').collect();
    if parts.len() < 2 || parts[0].is_empty() || parts[1].is_empty() {
        return Ok(None);
    }
    let owner = parts[0];
    let repo = parts[1].trim_end_matches(".git");
    if !valid_owner(owner) || !valid_owner(repo) {
        return Ok(None);
    }
    let mut branch = None;
    let mut path = None;
    if parts.len() > 3 && matches!(parts[2], "tree" | "blob" | "raw") {
        branch = Some(parts[3].to_string());
        if parts.len() > 4 {
            path = Some(parts[4..].join("/"));
        }
    } else if parts.len() > 2 && !parts[2].is_empty() {
        // github.com/owner/repo/<path> — не tree, но путь тоже поддержим.
        path = Some(parts[2..].join("/"));
    }
    Ok(Some(BuildSource::Github {
        owner: owner.to_string(),
        repo: repo.to_string(),
        branch,
        path,
    }))
}

fn valid_owner(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 100
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
                (byte as char).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

fn encode_path(value: &str) -> String {
    value.split('/').map(encode).collect::<Vec<_>>().join("/")
}

/// Записывает JSON версии рядом с jar, чтобы папка была похожа на
/// нормальную установку Minecraft.
pub fn write_version_json(game_dir: &Path, version: &Version, id: &str) -> Result<()> {
    let directory = game_dir.join("versions").join(crate::hashes::safe_name(id));
    std::fs::create_dir_all(&directory)
        .with_context(|| format!("не удалось создать {}", directory.display()))?;
    let path = directory.join(format!("{}.json", crate::hashes::safe_name(id)));
    let bytes = serde_json::to_vec_pretty(version)?;
    std::fs::write(&path, bytes)
        .with_context(|| format!("не удалось записать {}", path.display()))?;
    Ok(())
}

/// Стандартные папки игрового профиля. Игра создаст недостающие сама, но
/// так папка сразу выглядит знакомо.
pub fn ensure_standard_dirs(game_dir: &Path) -> Result<()> {
    for name in [
        "mods",
        "saves",
        "screenshots",
        "resourcepacks",
        "shaderpacks",
        "config",
        "crash-reports",
        "logs",
        "versions",
        "libraries",
        "assets",
        "instances",
    ] {
        std::fs::create_dir_all(game_dir.join(name))
            .with_context(|| format!("не удалось создать {name}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(text: &str) -> BuildSpec {
        BuildSpec::parse(text.as_bytes()).unwrap()
    }

    #[test]
    fn parses_minimal_build() {
        let spec = spec(r#"{"minecraft":"1.21.1","mods":[]}"#);
        assert_eq!(spec.minecraft, "1.21.1");
        assert_eq!(spec.name, "Сборка");
        assert!(spec.loader.is_none());
    }

    #[test]
    fn parses_loader_string_and_objects() {
        let spec = spec(
            r#"{"minecraft":"1.21.1","loader":"fabric","mods":["sodium",{"slug":"iris","versionId":"abc123"}]}"#,
        );
        assert_eq!(spec.loader.unwrap().kind, LoaderKind::Fabric);
        assert_eq!(spec.mods.len(), 2);
        assert_eq!(spec.mods[1].version_id.as_deref(), Some("abc123"));
    }

    #[test]
    fn parses_old_pack_format() {
        let spec = spec(
            r#"{"revision":3,"minecraft":"26.3","server":"example.org","loader":{"type":"fabric","version":"0.20.1"},"mods":[{"name":"Fabric API","versionId":"nhe4QKNC","release":"0.169.0"}]}"#,
        );
        assert_eq!(spec.minecraft, "26.3");
        assert_eq!(spec.loader.unwrap().version.as_deref(), Some("0.20.1"));
        assert_eq!(spec.mods[0].name.as_deref(), Some("Fabric API"));
        assert_eq!(spec.mods[0].version_id.as_deref(), Some("nhe4QKNC"));
    }

    #[test]
    fn rejects_mods_without_ids() {
        assert!(BuildSpec::parse(br#"{"minecraft":"1.21","mods":[{"name":"X"}]}"#).is_err());
    }

    #[test]
    fn rejects_too_many_mods() {
        let mods = (0..=MAX_BUILD_MODS)
            .map(|index| format!("\"mod{index}\""))
            .collect::<Vec<_>>()
            .join(",");
        let text = format!(r#"{{"minecraft":"1.21","mods":[{mods}]}}"#);
        assert!(BuildSpec::parse(text.as_bytes()).is_err());
    }

    #[test]
    fn parses_github_links() {
        let source = BuildSource::from_input("https://github.com/owner/repo").unwrap();
        assert!(
            matches!(source, BuildSource::Github { owner, repo, .. } if owner == "owner" && repo == "repo")
        );
        let source = BuildSource::from_input("owner/repo/tree/main/config/pack.json").unwrap();
        match source {
            BuildSource::Github { branch, path, .. } => {
                assert_eq!(branch.as_deref(), Some("main"));
                assert_eq!(path.as_deref(), Some("config/pack.json"));
            }
            _ => panic!("ожидался GitHub"),
        }
        let source =
            BuildSource::from_input("https://github.com/owner/repo/raw/main/build.json").unwrap();
        assert!(matches!(
            source,
            BuildSource::Github { branch, path, .. }
                if branch.as_deref() == Some("main") && path.as_deref() == Some("build.json")
        ));
        let source = BuildSource::from_input("https://github.com/zxeinc/okruga_mods/").unwrap();
        assert!(
            matches!(source, BuildSource::Github { owner, repo, branch, path }
                if owner == "zxeinc"
                    && repo == "okruga_mods"
                    && branch.is_none()
                    && path.is_none())
        );
        let source = BuildSource::from_input(
            "https://github.com/zxeinc/okruga_mods/?tab=readme-ov-file#top",
        )
        .unwrap();
        assert!(
            matches!(source, BuildSource::Github { owner, repo, branch, path }
                if owner == "zxeinc"
                    && repo == "okruga_mods"
                    && branch.is_none()
                    && path.is_none())
        );
    }

    #[test]
    fn local_source_path_is_absolute() {
        let source = BuildSource::local("relative/build.json");
        match source {
            BuildSource::Local { path } => assert!(path.is_absolute(), "{}", path.display()),
            _ => panic!("ожидался Local"),
        }
    }

    #[test]
    fn distinguishes_explicit_build_files() {
        assert!(is_explicit_build_file("build.json"));
        assert!(is_explicit_build_file("config/Pack.JSON"));
        assert!(is_explicit_build_file("modrinth/MyPack.mrpack"));
        assert!(!is_explicit_build_file("extra/data.json"));
        assert!(!is_explicit_build_file("jars.json"));
    }

    fn sample_jar_names() -> Vec<String> {
        [
            "ConfigSearch-fabric-26.4-1.1.1.jar",
            "PlayerAnimationLibMerged-1.3.1+mc.26.x.jar",
            "borrowed-echo-1.0.5+fabric26.4.jar",
            "cloth-config-fabric-26.4.173.jar",
            "emotecraft-for-MC26.1-26.4-3.6.0-b.build.182.jar",
            "fabric-api-0.169.4+26.4.jar",
            "fsit-3.1.0-alpha.2+mc26.4.jar",
            "modmenu-22.0.0-rc.1.jar",
            "notenoughanimations-fabric-1.12.8-mc26.4.jar",
            "okruga_media-0.1.3.jar",
            "sodium-fabric-0.9.4+mc26.4.jar",
            "sound-physics-remastered-fabric-1.5.4+26.4.jar",
            "vcinteraction-fabric-1.0.8+26.4.jar",
            "voicechat-fabric-2.6.28+26.4.jar",
        ]
        .into_iter()
        .map(str::to_string)
        .collect()
    }

    #[test]
    fn infers_minecraft_and_loader_from_jar_names() {
        let names = sample_jar_names();
        assert_eq!(infer_loader_from_jar_names(&names), LoaderKind::Fabric);
        let versions: Vec<crate::meta::VersionRef> = [
            ("26.4", "release"),
            ("26.3", "release"),
            ("26.1", "release"),
            ("1.21.1", "release"),
            ("1.21", "release"),
            ("1.0", "release"),
        ]
        .into_iter()
        .map(|(id, kind)| crate::meta::VersionRef {
            id: id.to_string(),
            kind: kind.to_string(),
            ..Default::default()
        })
        .collect();
        assert_eq!(
            infer_minecraft_from_manifest(&names, &versions).as_deref(),
            Some("26.4")
        );
        assert_eq!(infer_minecraft_heuristic(&names).as_deref(), Some("26.4"));
        assert_eq!(infer_minecraft_from_manifest(&names, &[]), None);
    }

    #[test]
    fn prefers_longer_and_newer_minecraft_versions() {
        let names: Vec<String> = ["sodium-fabric-0.6.0+mc1.21.1.jar", "iris-mc1.21.1.jar"]
            .into_iter()
            .map(str::to_string)
            .collect();
        let versions: Vec<crate::meta::VersionRef> = ["1.21", "1.21.1", "1.20.1"]
            .into_iter()
            .map(|id| crate::meta::VersionRef {
                id: id.to_string(),
                kind: "release".to_string(),
                ..Default::default()
            })
            .collect();
        assert_eq!(
            infer_minecraft_from_manifest(&names, &versions).as_deref(),
            Some("1.21.1")
        );
        assert_eq!(infer_loader_from_jar_names(&names), LoaderKind::Fabric);
        let names = vec![
            "mod-neoforge-1.0.jar".to_string(),
            "other-forge-1.0.jar".to_string(),
        ];
        assert_eq!(infer_loader_from_jar_names(&names), LoaderKind::NeoForge);
    }

    #[tokio::test]
    async fn github_mod_repo_builds_spec_without_network() {
        let dir = std::env::temp_dir().join(format!(
            "okruga-gh-mod-repo-test-{}",
            crate::hashes::now_secs()
        ));
        std::fs::create_dir_all(dir.join("meta")).unwrap();
        std::fs::write(
            dir.join("meta/version_manifest_v2.json"),
            br#"{"latest":{"release":"26.4","snapshot":"26.4"},"versions":[{"id":"26.4","type":"release","url":"https://example.invalid/26.4.json"}]}"#,
        )
        .unwrap();
        let launcher = crate::Launcher::new(Some(dir.clone())).unwrap();
        let sha = |ch: char| std::iter::repeat_n(ch, 40).collect::<String>();
        let items = vec![
            serde_json::json!({"path":"fabric-api-0.169.4+26.4.jar","type":"blob","sha":sha('a'),"size":123}),
            serde_json::json!({"path":"mods/ConfigSearch-fabric-26.4-1.1.1.jar","type":"blob","sha":sha('b'),"size":50}),
            serde_json::json!({"path":"gradle/wrapper/gradle-wrapper.jar","type":"blob","sha":sha('c'),"size":10}),
            serde_json::json!({"path":"mods/src-tool-sources.jar","type":"blob","sha":sha('d'),"size":10}),
            serde_json::json!({"path":"README.md","type":"blob","sha":sha('e'),"size":10}),
            serde_json::json!({"path":"mods","type":"tree","sha":sha('f')}),
        ];
        let fetched = launcher
            .fetch_github_mod_repo("owner", "repo", "main", &items)
            .await
            .unwrap();
        assert_eq!(fetched.spec.name, "repo");
        assert_eq!(fetched.spec.minecraft, "26.4");
        assert_eq!(
            fetched.spec.loader.as_ref().map(|loader| loader.kind),
            Some(LoaderKind::Fabric)
        );
        assert_eq!(fetched.spec.mods.len(), 2);
        assert!(fetched.path.is_none());
        let api = fetched
            .spec
            .mods
            .iter()
            .find(|entry| entry.filename.as_deref() == Some("fabric-api-0.169.4+26.4.jar"))
            .unwrap();
        assert_eq!(api.git_sha1.as_deref(), Some(sha('a').as_str()));
        assert_eq!(api.size, Some(123));
        assert!(api
            .url
            .as_deref()
            .unwrap()
            .contains("fabric-api-0.169.4%2B26.4.jar"));
        let nested = fetched
            .spec
            .mods
            .iter()
            .find(|entry| entry.filename.as_deref() == Some("ConfigSearch-fabric-26.4-1.1.1.jar"))
            .unwrap();
        assert_eq!(nested.git_sha1.as_deref(), Some(sha('b').as_str()));
        assert!(matches!(
            &fetched.source,
            BuildSource::Github { owner, repo, branch, path }
                if owner == "owner"
                    && repo == "repo"
                    && branch.as_deref() == Some("main")
                    && path.is_none()
        ));
        let again = launcher
            .fetch_github_mod_repo("owner", "repo", "main", &items)
            .await
            .unwrap();
        assert_eq!(again.spec.identity, fetched.spec.identity);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn rejects_non_http_direct_mod_urls() {
        let http = crate::http::Http::new().unwrap();
        let entry = BuildMod {
            slug: None,
            version_id: None,
            name: Some("bad".to_string()),
            url: Some("file:///etc/passwd".to_string()),
            sha512: None,
            filename: Some("bad.jar".to_string()),
            size: None,
            git_sha1: None,
        };
        let empty_versions = HashMap::new();
        let empty_slugs = HashMap::new();
        let empty_infos = HashMap::new();
        let error = resolve_build_mod(
            &http,
            &entry,
            "26.4",
            LoaderKind::Fabric,
            &empty_versions,
            &empty_slugs,
            &empty_infos,
        )
        .await
        .unwrap_err();
        assert!(format!("{error:#}").contains("https://"));
    }

    #[test]
    fn git_sha1_changes_build_identity() {
        let make = |sha: &str| {
            spec(&format!(
                r#"{{"name":"Repo","minecraft":"26.4","loader":"fabric","mods":[{{"name":"a.jar","filename":"a.jar","url":"https://raw.githubusercontent.com/o/r/main/a.jar","gitSha1":"{sha}","size":10}}]}}"#
            ))
        };
        let first = make("1111111111111111111111111111111111111111");
        let second = make("2222222222222222222222222222222222222222");
        assert_eq!(
            first.mods[0].git_sha1.as_deref(),
            Some("1111111111111111111111111111111111111111")
        );
        assert_ne!(first.identity, second.identity);
        let alias = spec(
            r#"{"minecraft":"26.4","mods":[{"url":"https://example.com/a.jar","filename":"a.jar","name":"a","git_sha1":"1111111111111111111111111111111111111111"}]}"#,
        );
        assert_eq!(
            alias.mods[0].git_sha1.as_deref(),
            first.mods[0].git_sha1.as_deref()
        );
    }

    #[test]
    fn identity_ignores_unknown_fields() {
        let a = spec(r#"{"minecraft":"1.21","mods":[],"server":"x"}"#);
        let b = spec(r#"{"minecraft":"1.21","mods":[],"revision":2}"#);
        assert_eq!(a.identity, b.identity);
    }

    #[test]
    fn raw_github_is_url() {
        let source =
            BuildSource::from_input("https://raw.githubusercontent.com/o/r/main/build.json")
                .unwrap();
        assert!(matches!(source, BuildSource::Url { .. }));
    }

    #[tokio::test]
    async fn local_build_refetch_detects_changes() {
        let dir = std::env::temp_dir().join(format!(
            "okruga-local-build-test-{}",
            crate::hashes::now_secs()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("build.json");
        std::fs::write(
            &path,
            br#"{"minecraft":"26.4","loader":"fabric","mods":[{"slug":"sodium"}]}"#,
        )
        .unwrap();
        let launcher = crate::Launcher::new(Some(dir.clone())).unwrap();
        let source = BuildSource::Local { path: path.clone() };
        let first = launcher.fetch_build(&source).await.unwrap();
        let second = launcher.fetch_build(&source).await.unwrap();
        assert_eq!(first.spec.identity, second.spec.identity);
        std::fs::write(
            &path,
            br#"{"minecraft":"26.4","loader":"fabric","mods":[{"slug":"lithium"}]}"#,
        )
        .unwrap();
        let changed = launcher.fetch_build(&source).await.unwrap();
        assert_ne!(first.spec.identity, changed.spec.identity);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn version_json_is_written_next_to_jar() {
        let dir = std::env::temp_dir().join(format!(
            "okruga-version-json-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let version = Version {
            id: "1.21.1".to_string(),
            ..Default::default()
        };
        write_version_json(&dir, &version, "1.21.1").unwrap();
        assert!(dir.join("versions/1.21.1/1.21.1.json").is_file());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn merges_parallel_groups_in_order() {
        let make = |index: usize| ProfileMod {
            project: format!("p{index}"),
            version_id: format!("v{index}"),
            name: format!("Mod {index}"),
            filename: format!("f{index}.jar"),
            enabled: true,
            url: None,
            sha512: None,
            size: None,
            git_sha1: None,
        };
        let mut groups = Vec::new();
        for index in (0..90).rev() {
            groups.push((index, Ok(vec![make(index)])));
        }
        groups.push((
            5,
            Ok(vec![ProfileMod {
                project: "p5".to_string(),
                version_id: "other".to_string(),
                name: "Другая версия".to_string(),
                filename: "f5-other.jar".to_string(),
                enabled: true,
                url: None,
                sha512: None,
                size: None,
                git_sha1: None,
            }]),
        ));
        let mods = merge_build_mod_groups(groups).unwrap();
        assert_eq!(mods.len(), 90);
        assert_eq!(mods[0].project, "p0");
        assert_eq!(mods[89].project, "p89");
        assert_eq!(mods[5].version_id, "v5");

        let groups: Vec<_> = (0..=MAX_BUILD_MODS)
            .map(|index| (index, Ok(vec![make(index)])))
            .collect();
        assert!(merge_build_mod_groups(groups).is_err());
    }

    #[test]
    fn path_encoding_is_safe() {
        assert_eq!(encode_path("config/my pack.json"), "config/my%20pack.json");
    }

    #[test]
    fn parses_mrpack_and_limits_index() {
        use std::io::Write;

        fn archive(index: &[u8], extra: &[(&str, &[u8])]) -> Vec<u8> {
            let mut buffer = std::io::Cursor::new(Vec::new());
            {
                let mut zip = zip::ZipWriter::new(&mut buffer);
                let options = zip::write::SimpleFileOptions::default();
                zip.start_file("modrinth.index.json", options).unwrap();
                zip.write_all(index).unwrap();
                for (name, bytes) in extra {
                    zip.start_file(*name, options).unwrap();
                    zip.write_all(bytes).unwrap();
                }
                zip.finish().unwrap();
            }
            buffer.into_inner()
        }

        let index = br#"{"name":"Pack","dependencies":{"minecraft":"1.21.1","fabric-loader":"0.16.9"},"files":[{"path":"mods/sodium.jar","downloads":["https://example.com/sodium.jar"],"hashes":{"sha512":"aa"},"fileSize":123}]}"#;
        let bytes = archive(
            index,
            &[
                ("overrides/config/x.txt", b"hello"),
                ("overrides/config/a..b.txt", b"dots"),
                ("overrides/../evil.txt", b"bad"),
            ],
        );
        let spec = BuildSpec::parse_mrpack(&bytes).unwrap();
        assert_eq!(spec.name, "Pack");
        assert_eq!(spec.minecraft, "1.21.1");
        assert_eq!(
            spec.loader.map(|loader| loader.kind),
            Some(LoaderKind::Fabric)
        );
        assert_eq!(spec.mods.len(), 1);
        assert_eq!(spec.overrides.len(), 2);
        assert_eq!(spec.overrides[0].path, "config/x.txt");
        assert_eq!(spec.overrides[0].bytes, b"hello");
        assert_eq!(spec.overrides[1].path, "config/a..b.txt");

        let changed = archive(index, &[("overrides/config/x.txt", b"hello2")]);
        let changed = BuildSpec::parse_mrpack(&changed).unwrap();
        assert_ne!(spec.identity, changed.identity);
        let empty_a = BuildSpec::parse_mrpack(&archive(index, &[])).unwrap();
        let empty_b = BuildSpec::parse_mrpack(&archive(index, &[])).unwrap();
        assert_eq!(empty_a.identity, empty_b.identity);

        let mut big_index = vec![b' '; (MAX_INDEX_BYTES + 1) as usize];
        big_index[0] = b'{';
        let big = archive(&big_index, &[]);
        assert!(BuildSpec::parse_mrpack(&big).is_err());
    }

    #[tokio::test]
    #[ignore = "requires network access to Modrinth"]
    async fn live_resolves_large_build_with_batched_roots() {
        let http = Http::new().unwrap();
        let slugs = [
            "sodium",
            "lithium",
            "iris",
            "indium",
            "ferrite-core",
            "modmenu",
            "cloth-config",
            "rei",
            "appleskin",
            "entityculling",
            "immediatelyfast",
            "continuity",
            "lambdynamiclights",
            "cull-leaves",
        ];
        let mut mods = Vec::new();
        for slug in slugs {
            let entry =
                crate::modrinth::resolve_slug(&http, slug, "1.21.1", Some(LoaderKind::Fabric))
                    .await
                    .unwrap();
            mods.push(BuildMod {
                slug: None,
                version_id: Some(entry.version_id),
                name: Some(entry.name),
                url: None,
                sha512: None,
                filename: None,
                size: None,
                git_sha1: None,
            });
        }
        let spec = BuildSpec {
            name: "Large live build".to_string(),
            minecraft: "1.21.1".to_string(),
            loader: Some(BuildLoader {
                kind: LoaderKind::Fabric,
                version: Some("0.19.3".to_string()),
            }),
            mods,
            overrides: Vec::new(),
            identity: String::new(),
        };
        let dir = std::env::temp_dir().join(format!(
            "okruga-live-batched-build-{}",
            crate::hashes::now_secs()
        ));
        let launcher = crate::Launcher::new(Some(dir.clone())).unwrap();
        let resolved = launcher.resolve_build(&spec).await.unwrap();
        assert!(
            resolved.mods.len() >= slugs.len(),
            "модов: {}",
            resolved.mods.len()
        );
        let mut seen = HashSet::new();
        let mut sodium = 0;
        for entry in &resolved.mods {
            assert!(
                seen.insert(entry.project.to_lowercase()),
                "дубликат проекта {}",
                entry.project
            );
            if entry.project == "sodium" {
                sodium += 1;
            }
        }
        assert_eq!(sodium, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    #[ignore = "requires network access to Modrinth"]
    async fn live_resolves_large_slug_build_with_batched_roots() {
        let slugs = [
            "sodium",
            "lithium",
            "iris",
            "indium",
            "ferrite-core",
            "modmenu",
            "cloth-config",
            "rei",
            "appleskin",
            "entityculling",
            "immediatelyfast",
            "continuity",
            "lambdynamiclights",
            "cull-leaves",
        ];
        let mods: Vec<BuildMod> = slugs
            .iter()
            .map(|slug| BuildMod {
                slug: Some((*slug).to_string()),
                version_id: None,
                name: Some((*slug).to_string()),
                url: None,
                sha512: None,
                filename: None,
                size: None,
                git_sha1: None,
            })
            .collect();
        let spec = BuildSpec {
            name: "Large slug live build".to_string(),
            minecraft: "1.21.1".to_string(),
            loader: Some(BuildLoader {
                kind: LoaderKind::Fabric,
                version: Some("0.19.3".to_string()),
            }),
            mods,
            overrides: Vec::new(),
            identity: String::new(),
        };
        let dir = std::env::temp_dir().join(format!(
            "okruga-live-slug-build-{}",
            crate::hashes::now_secs()
        ));
        let launcher = crate::Launcher::new(Some(dir.clone())).unwrap();
        let resolved = launcher.resolve_build(&spec).await.unwrap();
        assert!(
            resolved.mods.len() >= slugs.len(),
            "модов: {}",
            resolved.mods.len()
        );
        let mut seen = HashSet::new();
        let mut sodium = 0;
        for entry in &resolved.mods {
            assert!(
                seen.insert(entry.project.to_lowercase()),
                "дубликат проекта {}",
                entry.project
            );
            if entry.project == "sodium" {
                sodium += 1;
            }
        }
        assert_eq!(sodium, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    #[ignore = "requires network access to GitHub"]
    async fn live_fetches_github_mod_repo() {
        let dir =
            std::env::temp_dir().join(format!("okruga-live-gh-repo-{}", crate::hashes::now_secs()));
        let launcher = crate::Launcher::new(Some(dir.clone())).unwrap();
        let source = BuildSource::from_input("https://github.com/zxeinc/okruga_mods/").unwrap();
        let fetched = launcher.fetch_build(&source).await.unwrap();
        assert_eq!(fetched.spec.name, "okruga_mods");
        assert_eq!(fetched.spec.minecraft, "26.4");
        assert_eq!(
            fetched.spec.loader.as_ref().map(|loader| loader.kind),
            Some(LoaderKind::Fabric)
        );
        assert!(
            fetched.spec.mods.len() >= 14,
            "модов: {}",
            fetched.spec.mods.len()
        );
        assert!(fetched.path.is_none());
        assert!(matches!(
            &fetched.source,
            BuildSource::Github { branch, path, .. } if branch.is_none() && path.is_none()
        ));
        for entry in &fetched.spec.mods {
            let sha = entry.git_sha1.as_deref().expect("git sha");
            assert_eq!(sha.len(), 40);
            assert!(entry.url.as_deref().unwrap().contains("/main/"));
            assert!(entry.filename.as_deref().unwrap().ends_with(".jar"));
        }
        let again = launcher.fetch_build(&source).await.unwrap();
        assert_eq!(again.spec.identity, fetched.spec.identity);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
