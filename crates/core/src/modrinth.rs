//! Клиент API Modrinth: точная версия мода и её основной файл.

use crate::http::Http;
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

const API_BASE: &str = "https://api.modrinth.com/v2/version";
const PROJECT_BASE: &str = "https://api.modrinth.com/v2/project";
const SEARCH_URL: &str = "https://api.modrinth.com/v2/search";
const TAG_BASE: &str = "https://api.modrinth.com/v2/tag";

#[derive(Clone, Debug, Default, Deserialize)]
pub struct SearchHit {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub follows: u64,
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub versions: Vec<String>,
    #[serde(default)]
    pub date_modified: Option<String>,
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub gallery: Vec<String>,
    #[serde(default)]
    pub color: Option<u32>,
}

impl SearchHit {
    /// Уже установлен ли проект в профиле (по slug).
    pub fn installed_in(&self, mods: &[crate::instance::ProfileMod]) -> bool {
        mods.iter()
            .any(|entry| entry.project.eq_ignore_ascii_case(&self.slug))
    }
}

#[derive(Clone, Debug, Default)]
pub struct SearchPage {
    pub hits: Vec<SearchHit>,
    pub total_hits: usize,
    pub offset: usize,
}

impl SearchPage {
    pub fn has_more(&self) -> bool {
        self.offset + self.hits.len() < self.total_hits
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Relevance,
    Downloads,
    Follows,
    Newest,
    Updated,
}

impl Sort {
    pub fn api(self) -> &'static str {
        match self {
            Self::Relevance => "relevance",
            Self::Downloads => "downloads",
            Self::Follows => "follows",
            Self::Newest => "newest",
            Self::Updated => "updated",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Relevance => "По релевантности",
            Self::Downloads => "По загрузкам",
            Self::Follows => "По подпискам",
            Self::Newest => "Новые",
            Self::Updated => "Обновлённые",
        }
    }
}

#[derive(Debug, Deserialize)]
struct SearchResponse {
    #[serde(default)]
    hits: Vec<SearchHit>,
    #[serde(default)]
    total_hits: usize,
    #[serde(default)]
    offset: usize,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct GalleryItem {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub featured: bool,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct License {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Project {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub client_side: String,
    #[serde(default)]
    pub server_side: String,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub followers: u64,
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    pub gallery: Vec<GalleryItem>,
    #[serde(default)]
    pub issues_url: Option<String>,
    #[serde(default)]
    pub source_url: Option<String>,
    #[serde(default)]
    pub wiki_url: Option<String>,
    #[serde(default)]
    pub discord_url: Option<String>,
    #[serde(default)]
    pub license: Option<License>,
    #[serde(default)]
    pub published: String,
    #[serde(default)]
    pub updated: String,
    #[serde(default)]
    pub game_versions: Vec<String>,
    #[serde(default)]
    pub loaders: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Tag {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub project_type: String,
    #[serde(default)]
    pub header: String,
    #[serde(default)]
    pub icon: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Version {
    pub id: String,
    #[serde(default)]
    pub project_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version_number: String,
    #[serde(default)]
    pub files: Vec<File>,
    #[serde(default)]
    pub dependencies: Vec<Dependency>,
    #[serde(default)]
    pub game_versions: Vec<String>,
    #[serde(default)]
    pub loaders: Vec<String>,
    #[serde(default)]
    pub version_type: String,
    #[serde(default)]
    pub changelog: Option<String>,
    #[serde(default)]
    pub date_published: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct File {
    pub url: String,
    pub filename: String,
    #[serde(default)]
    pub primary: bool,
    pub size: u64,
    #[serde(default)]
    pub hashes: HashMap<String, String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Dependency {
    #[serde(default)]
    pub version_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub dependency_type: String,
}

impl Version {
    /// Основной файл версии; если Modrinth не пометил его, берём первый.
    pub fn primary_file(&self) -> Option<&File> {
        self.files
            .iter()
            .find(|file| file.primary)
            .or_else(|| self.files.first())
    }

    pub fn sha512(&self) -> Option<&str> {
        self.primary_file()
            .and_then(|file| file.hashes.get("sha512"))
            .map(String::as_str)
    }
}

pub async fn fetch(http: &Http, version_id: &str) -> Result<Version> {
    if version_id.is_empty()
        || version_id.len() > 64
        || !version_id.chars().all(|c| c.is_ascii_alphanumeric())
    {
        bail!("некорректный id версии Modrinth: {version_id}");
    }
    http.get_json(&format!("{API_BASE}/{version_id}"))
        .await
        .with_context(|| format!("Modrinth: версия {version_id} не найдена"))
}

/// Проверяет и кодирует список id для пакетных `?ids=[...]` запросов.
fn encode_ids(ids: &[String]) -> Result<String> {
    for id in ids {
        if id.is_empty() || id.len() > 64 || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
            bail!("некорректный id Modrinth: {id}");
        }
    }
    Ok(percent(&serde_json::to_string(ids)?))
}

/// Пакетно загружает версии по id. Возвращает карту id → версия.
pub(crate) async fn fetch_many(http: &Http, ids: &[String]) -> Result<HashMap<String, Version>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let encoded = encode_ids(ids)?;
    let versions: Vec<Version> = http
        .get_json(&format!("{API_BASE}s?ids={encoded}"))
        .await
        .with_context(|| format!("Modrinth: не удалось получить {} версий", ids.len()))?;
    Ok(versions
        .into_iter()
        .map(|version| (version.id.clone(), version))
        .collect())
}

/// Находит актуальную версию мода по slug проекта для игры и загрузчика.
pub async fn resolve_slug(
    http: &Http,
    slug: &str,
    minecraft: &str,
    loader: Option<crate::manifest::LoaderKind>,
) -> Result<crate::instance::ProfileMod> {
    let slug = slug.trim();
    if slug.is_empty()
        || slug.len() > 64
        || !slug
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        bail!("некорректный slug Modrinth: {slug}");
    }
    let project: serde_json::Value = http
        .get_json(&format!("{PROJECT_BASE}/{slug}"))
        .await
        .with_context(|| format!("Modrinth: проект {slug} не найден"))?;
    let id = project
        .get("id")
        .and_then(|value| value.as_str())
        .context("у проекта Modrinth нет id")?;
    let title = project
        .get("title")
        .and_then(|value| value.as_str())
        .unwrap_or(slug)
        .to_string();

    let encoded_mc = format!("%5B%22{}%22%5D", percent(minecraft));
    let loaders: Vec<Option<&str>> = match loader {
        Some(crate::manifest::LoaderKind::Quilt) => vec![Some("quilt"), Some("fabric")],
        Some(crate::manifest::LoaderKind::Fabric) => vec![Some("fabric")],
        Some(crate::manifest::LoaderKind::Forge) => vec![Some("forge")],
        Some(crate::manifest::LoaderKind::NeoForge) => vec![Some("neoforge")],
        Some(crate::manifest::LoaderKind::OptiFine) => vec![None],
        None => vec![None],
    };
    let mut found = None;
    let mut last_error = None;
    let mut any_success = false;
    for loader_name in loaders {
        let mut url = format!("{PROJECT_BASE}/{id}/version?game_versions={encoded_mc}");
        if let Some(name) = loader_name {
            url.push_str(&format!("&loaders=%5B%22{name}%22%5D"));
        }
        match http.get_json::<Vec<Version>>(&url).await {
            Ok(versions) => {
                any_success = true;
                if let Some(version) = preferred_version(&versions) {
                    found = Some(version);
                    break;
                }
            }
            Err(error) => last_error = Some(error),
        }
    }
    if found.is_none() && !any_success {
        if let Some(error) = last_error {
            return Err(error)
                .with_context(|| format!("Modrinth: нет версий {slug} для {minecraft}"));
        }
    }
    let version =
        found.with_context(|| format!("у {slug} нет версии для Minecraft {minecraft}"))?;
    let version_id = version.id.clone();
    let file = version
        .primary_file()
        .with_context(|| format!("у версии {slug} нет файлов"))?;
    Ok(crate::instance::ProfileMod {
        project: slug.to_string(),
        version_id,
        name: title,
        filename: file.filename.clone(),
        enabled: true,
        url: None,
        sha512: None,
        size: None,
        git_sha1: None,
    })
}

/// Выбирает подходящую версию проекта по slug. Использует endpoint
/// `/project/{slug}/version`, поэтому не требует отдельного запроса проекта.
pub(crate) async fn select_slug_version(
    http: &Http,
    slug: &str,
    minecraft: &str,
    loader: Option<crate::manifest::LoaderKind>,
) -> Result<Version> {
    let slug = slug.trim();
    if slug.is_empty()
        || slug.len() > 64
        || !slug
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        bail!("некорректный slug Modrinth: {slug}");
    }
    let encoded_mc = format!("%5B%22{}%22%5D", percent(minecraft));
    let loaders: Vec<Option<&str>> = match loader {
        Some(crate::manifest::LoaderKind::Quilt) => vec![Some("quilt"), Some("fabric")],
        Some(crate::manifest::LoaderKind::Fabric) => vec![Some("fabric")],
        Some(crate::manifest::LoaderKind::Forge) => vec![Some("forge")],
        Some(crate::manifest::LoaderKind::NeoForge) => vec![Some("neoforge")],
        Some(crate::manifest::LoaderKind::OptiFine) => vec![None],
        None => vec![None],
    };
    let mut last_error = None;
    let mut any_success = false;
    for loader_name in loaders {
        let mut url = format!("{PROJECT_BASE}/{slug}/version?game_versions={encoded_mc}");
        if let Some(name) = loader_name {
            url.push_str(&format!("&loaders=%5B%22{name}%22%5D"));
        }
        match http.get_json::<Vec<Version>>(&url).await {
            Ok(versions) => {
                any_success = true;
                if let Some(version) = preferred_version(&versions) {
                    return Ok(version);
                }
            }
            Err(error) => last_error = Some(error),
        }
    }
    if any_success {
        bail!("у {slug} нет версии для Minecraft {minecraft}");
    }
    if let Some(error) = last_error {
        return Err(error).with_context(|| format!("Modrinth: нет версий {slug} для {minecraft}"));
    }
    bail!("у {slug} нет версии для Minecraft {minecraft}")
}

/// Выбирает стабильный релиз, если он есть; иначе — первую доступную версию
/// (например, только beta/alpha). API Modrinth отдаёт версии новыми сверху.
fn preferred_version(versions: &[Version]) -> Option<Version> {
    versions
        .iter()
        .find(|version| version.version_type.is_empty() || version.version_type == "release")
        .or_else(|| versions.first())
        .cloned()
}

fn percent(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'-' | b'_' => {
                (byte as char).to_string()
            }
            other => format!("%{other:02X}"),
        })
        .collect()
}

/// Параметры постраничного поиска Modrinth.
pub struct SearchRequest<'a> {
    pub query: &'a str,
    pub minecraft: &'a str,
    pub loader: Option<crate::manifest::LoaderKind>,
    pub sort: Sort,
    pub categories: &'a [String],
    pub offset: usize,
    pub limit: usize,
}

/// Поиск модов под конкретную версию и загрузчик.
pub async fn search(
    http: &Http,
    query: &str,
    minecraft: &str,
    loader: Option<crate::manifest::LoaderKind>,
    limit: usize,
) -> Result<Vec<SearchHit>> {
    Ok(search_page(
        http,
        &SearchRequest {
            query,
            minecraft,
            loader,
            sort: Sort::Relevance,
            categories: &[],
            offset: 0,
            limit,
        },
    )
    .await?
    .hits)
}

/// Постраничный поиск с сортировкой и фильтром категорий.
pub async fn search_page(http: &Http, request: &SearchRequest<'_>) -> Result<SearchPage> {
    let minecraft = request.minecraft;
    let loader = request.loader;
    let categories = request.categories;
    let loader_categories: Vec<String> = match loader {
        Some(crate::manifest::LoaderKind::Quilt) => {
            vec!["quilt".to_string(), "fabric".to_string()]
        }
        Some(crate::manifest::LoaderKind::Fabric) => vec!["fabric".to_string()],
        Some(crate::manifest::LoaderKind::Forge) => vec!["forge".to_string()],
        Some(crate::manifest::LoaderKind::NeoForge) => vec!["neoforge".to_string()],
        _ => Vec::new(),
    };
    let mut groups: Vec<Vec<String>> = vec![
        vec!["project_type:mod".to_string()],
        vec![format!("versions:{minecraft}")],
    ];
    if !loader_categories.is_empty() {
        groups.push(
            loader_categories
                .into_iter()
                .map(|name| format!("categories:{name}"))
                .collect(),
        );
    }
    if !categories.is_empty() {
        groups.push(
            categories
                .iter()
                .map(|name| format!("categories:{name}"))
                .collect(),
        );
    }
    let facets = groups
        .iter()
        .map(|group| {
            let parts: Vec<String> = group
                .iter()
                .map(|value| percent(&format!("\"{value}\"")))
                .collect();
            format!("%5B{}%5D", parts.join("%2C"))
        })
        .collect::<Vec<_>>()
        .join("%2C");
    let facets = format!("%5B{facets}%5D");
    let url = format!(
        "{SEARCH_URL}?query={}&limit={}&offset={}&index={}&facets={}",
        percent(request.query.trim()),
        request.limit.clamp(1, 50),
        request.offset,
        request.sort.api(),
        facets
    );
    let response: SearchResponse = http.get_json(&url).await?;
    Ok(SearchPage {
        hits: response.hits,
        total_hits: response.total_hits,
        offset: response.offset,
    })
}

/// Список категорий модов для фильтров магазина.
const CATEGORY_PRIORITY: [&str; 19] = [
    "optimization",
    "technology",
    "magic",
    "adventure",
    "decoration",
    "library",
    "utility",
    "worldgen",
    "mobs",
    "equipment",
    "food",
    "storage",
    "transportation",
    "game-mechanics",
    "management",
    "minigame",
    "economy",
    "social",
    "cursed",
];

/// Запасной список категорий, если API тегов недоступен.
pub fn default_categories() -> Vec<Tag> {
    CATEGORY_PRIORITY[..12]
        .iter()
        .map(|name| Tag {
            name: (*name).to_string(),
            project_type: "mod".to_string(),
            header: "categories".to_string(),
            icon: None,
        })
        .collect()
}

pub async fn categories(http: &Http) -> Result<Vec<Tag>> {
    let tags: Vec<Tag> = http.get_json(&format!("{TAG_BASE}/category")).await?;
    let mut mods: Vec<Tag> = tags
        .into_iter()
        .filter(|tag| tag.project_type == "mod")
        .collect();
    let priority = |name: &str| {
        CATEGORY_PRIORITY
            .iter()
            .position(|value| *value == name)
            .unwrap_or(usize::MAX)
    };
    mods.sort_by(|left, right| {
        priority(&left.name)
            .cmp(&priority(&right.name))
            .then_with(|| left.name.cmp(&right.name))
    });
    Ok(mods)
}

/// Допустимое имя проекта Modrinth: slug или id из букв, цифр, `-`, `_`.
fn valid_project_ref(value: &str) -> bool {
    let value = value.trim();
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

/// Полная карточка проекта: описание, галерея, ссылки, лицензия.
pub async fn project(http: &Http, slug_or_id: &str) -> Result<Project> {
    let value = slug_or_id.trim();
    if !valid_project_ref(value) {
        bail!("некорректный проект Modrinth: {value}");
    }
    http.get_json(&format!("{PROJECT_BASE}/{value}"))
        .await
        .with_context(|| format!("Modrinth: проект {value} не найден"))
}

/// Версии проекта, совместимые с игрой и загрузчиком (новые сверху).
pub async fn project_versions(
    http: &Http,
    slug_or_id: &str,
    minecraft: &str,
    loader: Option<crate::manifest::LoaderKind>,
) -> Result<Vec<Version>> {
    let slug_or_id = slug_or_id.trim();
    if !valid_project_ref(slug_or_id) {
        bail!("некорректный проект Modrinth: {slug_or_id}");
    }
    let encoded_mc = format!("%5B%22{}%22%5D", percent(minecraft));
    let loaders: Vec<&str> = match loader {
        Some(crate::manifest::LoaderKind::Quilt) => vec!["quilt", "fabric"],
        Some(crate::manifest::LoaderKind::Fabric) => vec!["fabric"],
        Some(crate::manifest::LoaderKind::Forge) => vec!["forge"],
        Some(crate::manifest::LoaderKind::NeoForge) => vec!["neoforge"],
        Some(crate::manifest::LoaderKind::OptiFine) => vec![],
        None => vec![],
    };
    let variants: Vec<String> = if loaders.is_empty() {
        vec![format!(
            "{PROJECT_BASE}/{slug_or_id}/version?game_versions={encoded_mc}"
        )]
    } else {
        loaders
            .into_iter()
            .map(|loader| {
                format!(
                    "{PROJECT_BASE}/{slug_or_id}/version?game_versions={encoded_mc}&loaders=%5B%22{loader}%22%5D"
                )
            })
            .collect()
    };
    let mut last_error = None;
    let mut any_success = false;
    for url in variants {
        match http.get_json::<Vec<Version>>(&url).await {
            Ok(versions) if !versions.is_empty() => return Ok(versions),
            Ok(_) => any_success = true,
            Err(error) => last_error = Some(error),
        }
    }
    if any_success {
        return Ok(Vec::new());
    }
    if let Some(error) = last_error {
        return Err(error);
    }
    Ok(Vec::new())
}

#[derive(Clone, Debug)]
pub(crate) struct ProjectInfo {
    pub(crate) slug: String,
    pub(crate) title: String,
}

/// Пакетно загружает проекты; при ошибке/отсутствии возвращает то, что есть.
pub(crate) async fn project_info_many(
    http: &Http,
    project_ids: &[String],
) -> HashMap<String, ProjectInfo> {
    let mut unique = Vec::new();
    let mut seen = HashSet::new();
    for id in project_ids {
        if !id.is_empty() && seen.insert(id.clone()) {
            unique.push(id.clone());
        }
    }
    if unique.is_empty() {
        return HashMap::new();
    }
    let Ok(encoded) = encode_ids(&unique) else {
        return HashMap::new();
    };
    let Ok(values) = http
        .get_json::<Vec<serde_json::Value>>(&format!("{PROJECT_BASE}s?ids={encoded}"))
        .await
    else {
        return HashMap::new();
    };
    let mut result = HashMap::new();
    for value in values {
        let Some(id) = value.get("id").and_then(|value| value.as_str()) else {
            continue;
        };
        result.insert(
            id.to_string(),
            ProjectInfo {
                slug: value
                    .get("slug")
                    .and_then(|value| value.as_str())
                    .unwrap_or(id)
                    .to_string(),
                title: value
                    .get("title")
                    .and_then(|value| value.as_str())
                    .unwrap_or(id)
                    .to_string(),
            },
        );
    }
    result
}

async fn first_compatible_version(
    http: &Http,
    project_id: &str,
    minecraft: &str,
    loader: Option<crate::manifest::LoaderKind>,
) -> Result<Option<String>> {
    // Для Quilt перебираются quilt и fabric; ошибка одного варианта не
    // должна отменять уже успешный пустой ответ другого.
    let versions = project_versions(http, project_id, minecraft, loader).await?;
    Ok(preferred_version(&versions).map(|version| version.id))
}

fn validate_dependency(
    version: &Version,
    minecraft: &str,
    loader: Option<crate::manifest::LoaderKind>,
) -> Result<()> {
    if !version.game_versions.is_empty()
        && !version.game_versions.iter().any(|value| value == minecraft)
    {
        bail!(
            "зависимость {} не поддерживает Minecraft {}",
            version.name,
            minecraft
        );
    }
    if let Some(kind) = loader {
        if !version.loaders.is_empty() && !version.loaders.iter().any(|value| kind.accepts(value)) {
            bail!(
                "зависимость {} не поддерживает {}",
                version.name,
                kind.label()
            );
        }
    }
    Ok(())
}

async fn enqueue_dependencies(
    http: &Http,
    version: &Version,
    seen_projects: &HashSet<String>,
    seen_versions: &mut HashSet<String>,
    next_wave: &mut Vec<String>,
    minecraft: &str,
    loader: Option<crate::manifest::LoaderKind>,
) -> Result<()> {
    for dependency in &version.dependencies {
        if dependency.dependency_type != "required" {
            continue;
        }
        if let Some(project_id) = &dependency.project_id {
            if seen_projects.contains(project_id) {
                continue;
            }
        }
        let dependency_version = match (&dependency.version_id, &dependency.project_id) {
            // В Modrinth зависимость может быть задана только versionId,
            // без projectId — её всё равно нужно поставить.
            (Some(id), _) => id.clone(),
            (None, Some(project_id)) => {
                match first_compatible_version(http, project_id, minecraft, loader).await? {
                    Some(id) => id,
                    None => continue,
                }
            }
            (None, None) => continue,
        };
        if seen_versions.insert(dependency_version.clone()) {
            next_wave.push(dependency_version);
        }
    }
    Ok(())
}

/// Раскрывает зависимости уже загруженной корневой версии. Позволяет
/// `resolve_build` пакетно получить несколько top-level версий и не
/// запрашивать их повторно.
pub(crate) async fn resolve_loaded(
    http: &Http,
    root: Version,
    root_info: ProjectInfo,
    minecraft: &str,
    loader: Option<crate::manifest::LoaderKind>,
) -> Result<Vec<crate::instance::ProfileMod>> {
    validate_dependency(&root, minecraft, loader)?;
    let mut seen_versions = HashSet::new();
    seen_versions.insert(root.id.clone());
    let mut seen_projects = HashSet::new();
    if !root.project_id.is_empty() {
        seen_projects.insert(root.project_id.clone());
    }
    let mut result = Vec::new();
    let file = root
        .primary_file()
        .cloned()
        .with_context(|| format!("у мода {} нет файлов", root_info.title))?;
    result.push(crate::instance::ProfileMod {
        project: root_info.slug,
        version_id: root.id.clone(),
        name: root_info.title,
        filename: file.filename.clone(),
        enabled: true,
        url: None,
        sha512: None,
        size: None,
        git_sha1: None,
    });
    let mut wave = Vec::new();
    enqueue_dependencies(
        http,
        &root,
        &seen_projects,
        &mut seen_versions,
        &mut wave,
        minecraft,
        loader,
    )
    .await?;

    while !wave.is_empty() {
        let versions = fetch_many(http, &wave).await?;
        let mut items = Vec::with_capacity(wave.len());
        for id in &wave {
            let Some(version) = versions.get(id).cloned() else {
                bail!("Modrinth: версия {id} не найдена");
            };
            validate_dependency(&version, minecraft, loader)?;
            items.push(version);
        }
        let project_ids: Vec<String> = items
            .iter()
            .map(|version| version.project_id.clone())
            .filter(|id| !id.is_empty())
            .collect();
        let infos = project_info_many(http, &project_ids).await;

        let mut next_wave = Vec::new();
        for version in items {
            if !version.project_id.is_empty() && !seen_projects.insert(version.project_id.clone()) {
                continue;
            }
            if result.len() >= 40 {
                bail!("слишком много зависимостей мода");
            }
            let info = infos
                .get(&version.project_id)
                .cloned()
                .unwrap_or(ProjectInfo {
                    slug: version.project_id.clone(),
                    title: version.name.clone(),
                });
            let file = version
                .primary_file()
                .cloned()
                .with_context(|| format!("у мода {} нет файлов", info.title))?;
            result.push(crate::instance::ProfileMod {
                project: info.slug,
                version_id: version.id.clone(),
                name: info.title,
                filename: file.filename.clone(),
                enabled: true,
                url: None,
                sha512: None,
                size: None,
                git_sha1: None,
            });
            enqueue_dependencies(
                http,
                &version,
                &seen_projects,
                &mut seen_versions,
                &mut next_wave,
                minecraft,
                loader,
            )
            .await?;
        }
        wave = next_wave;
    }
    Ok(result)
}

/// Раскрывает обязательные зависимости выбранной версии мода.
pub async fn resolve_with_dependencies(
    http: &Http,
    version_id: &str,
    minecraft: &str,
    loader: Option<crate::manifest::LoaderKind>,
) -> Result<Vec<crate::instance::ProfileMod>> {
    let ids = vec![version_id.to_string()];
    let versions = fetch_many(http, &ids).await?;
    let root = versions
        .get(version_id)
        .cloned()
        .with_context(|| format!("Modrinth: версия {version_id} не найдена"))?;
    let infos = project_info_many(http, std::slice::from_ref(&root.project_id)).await;
    let info = infos.get(&root.project_id).cloned().unwrap_or(ProjectInfo {
        slug: root.project_id.clone(),
        title: root.name.clone(),
    });
    resolve_loaded(http, root, info, minecraft, loader).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn enqueues_required_dependency_with_only_version_id() {
        let http = Http::new().unwrap();
        let version: Version = serde_json::from_value(serde_json::json!({
            "id": "root",
            "dependencies": [
                { "version_id": "dep-version", "dependency_type": "required" },
                { "version_id": "optional-version", "dependency_type": "optional" }
            ]
        }))
        .unwrap();
        let seen_projects = HashSet::new();
        let mut seen_versions = HashSet::new();
        seen_versions.insert("root".to_string());
        let mut next = Vec::new();
        enqueue_dependencies(
            &http,
            &version,
            &seen_projects,
            &mut seen_versions,
            &mut next,
            "26.4",
            Some(crate::manifest::LoaderKind::Fabric),
        )
        .await
        .unwrap();
        assert_eq!(next, vec!["dep-version".to_string()]);
    }

    #[test]
    fn prefers_stable_release_for_auto_resolution() {
        let version = |id: &str, kind: &str| -> Version {
            serde_json::from_value(serde_json::json!({
                "id": id,
                "version_type": kind,
            }))
            .unwrap()
        };
        let list = vec![
            version("beta-new", "beta"),
            version("release-old", "release"),
            version("alpha", "alpha"),
        ];
        assert_eq!(preferred_version(&list).unwrap().id, "release-old");
        let only_beta = vec![version("beta", "beta")];
        assert_eq!(preferred_version(&only_beta).unwrap().id, "beta");
        let untyped = vec![version("untyped", "")];
        assert_eq!(preferred_version(&untyped).unwrap().id, "untyped");
        assert!(preferred_version(&[]).is_none());
    }

    #[test]
    fn rejects_unsafe_project_references() {
        assert!(valid_project_ref("sodium"));
        assert!(valid_project_ref("AANobbMI"));
        assert!(valid_project_ref("fabric-api"));
        assert!(!valid_project_ref(""));
        assert!(!valid_project_ref("../etc"));
        assert!(!valid_project_ref("slug?x=1"));
        assert!(!valid_project_ref("a/b"));
        assert!(!valid_project_ref(&"a".repeat(65)));
    }

    #[tokio::test]
    #[ignore = "requires network access to Modrinth"]
    async fn live_resolves_dependencies_in_parallel() {
        let http = Http::new().unwrap();
        let selected = resolve_slug(
            &http,
            "iris",
            "1.21.1",
            Some(crate::manifest::LoaderKind::Fabric),
        )
        .await
        .unwrap();
        let mods = resolve_with_dependencies(
            &http,
            &selected.version_id,
            "1.21.1",
            Some(crate::manifest::LoaderKind::Fabric),
        )
        .await
        .unwrap();
        assert!(
            mods.iter().any(|entry| entry.project == "sodium"),
            "{mods:?}"
        );
        let mut seen = HashSet::new();
        for entry in &mods {
            assert!(
                seen.insert(entry.project.to_lowercase()),
                "дубликат проекта {}",
                entry.project
            );
        }
    }

    #[test]
    fn batch_ids_are_validated_and_encoded() {
        let ids: Vec<String> = (0..100).map(|index| format!("id{index}")).collect();
        let encoded = encode_ids(&ids).unwrap();
        assert!(encoded.starts_with("%5B%22id0%22"));
        assert!(encoded.ends_with("%22%5D"));
        assert!(!encoded.contains(' '));
        assert!(encode_ids(&["bad/id".to_string()]).is_err());
        assert!(encode_ids(&["".to_string()]).is_err());
    }

    #[test]
    fn sort_labels_and_api_are_stable() {
        assert_eq!(Sort::default(), Sort::Relevance);
        assert_eq!(Sort::Downloads.api(), "downloads");
        assert_eq!(Sort::Updated.api(), "updated");
        assert!(!Sort::Newest.label().is_empty());
    }

    #[test]
    fn fallback_categories_start_with_popular_ones() {
        let categories = default_categories();
        assert!(categories.len() >= 10);
        assert_eq!(categories[0].name, "optimization");
        assert_eq!(categories[1].name, "technology");
        assert!(categories.iter().all(|tag| tag.project_type == "mod"));
    }

    #[test]
    fn search_page_knows_when_more_results_exist() {
        let page = SearchPage {
            hits: vec![SearchHit::default(); 24],
            total_hits: 100,
            offset: 0,
        };
        assert!(page.has_more());
        let last = SearchPage {
            hits: vec![SearchHit::default(); 4],
            total_hits: 100,
            offset: 96,
        };
        assert!(!last.has_more());
    }

    #[test]
    fn installed_hit_is_matched_by_slug_case_insensitively() {
        let hit = SearchHit {
            slug: "Sodium".to_string(),
            ..Default::default()
        };
        let mods = vec![crate::instance::ProfileMod {
            project: "sodium".to_string(),
            version_id: "abc".to_string(),
            name: "Sodium".to_string(),
            filename: "sodium.jar".to_string(),
            enabled: true,
            url: None,
            sha512: None,
            size: None,
            git_sha1: None,
        }];
        assert!(hit.installed_in(&mods));
    }
}

#[tokio::test]
#[ignore = "requires network access to Modrinth"]
async fn live_store_search_details_and_versions() {
    let http = Http::new().unwrap();
    let page = search_page(
        &http,
        &SearchRequest {
            query: "sodium",
            minecraft: "1.21.1",
            loader: Some(crate::manifest::LoaderKind::Fabric),
            sort: Sort::Relevance,
            categories: &[],
            offset: 0,
            limit: 10,
        },
    )
    .await
    .unwrap();
    assert!(!page.hits.is_empty(), "search returned no hits");
    let hit = page
        .hits
        .iter()
        .find(|hit| hit.slug == "sodium")
        .expect("sodium is missing from search");
    assert!(hit.downloads > 0);
    assert!(hit.icon_url.is_some());

    let page2 = search_page(
        &http,
        &SearchRequest {
            query: "sodium",
            minecraft: "1.21.1",
            loader: Some(crate::manifest::LoaderKind::Fabric),
            sort: Sort::Downloads,
            categories: &[],
            offset: 5,
            limit: 5,
        },
    )
    .await
    .unwrap();
    assert!(!page2.hits.is_empty());
    assert_eq!(page2.offset, 5);

    let optimization = vec!["optimization".to_string()];
    let filtered = search_page(
        &http,
        &SearchRequest {
            query: "",
            minecraft: "1.21.1",
            loader: Some(crate::manifest::LoaderKind::Fabric),
            sort: Sort::Downloads,
            categories: &optimization,
            offset: 0,
            limit: 10,
        },
    )
    .await
    .unwrap();
    assert!(!filtered.hits.is_empty());
    assert!(filtered
        .hits
        .iter()
        .all(|hit| hit.categories.iter().any(|value| value == "optimization")));

    let project = project(&http, &hit.slug).await.unwrap();
    assert!(!project.body.is_empty());

    let versions = project_versions(
        &http,
        &hit.slug,
        "1.21.1",
        Some(crate::manifest::LoaderKind::Fabric),
    )
    .await
    .unwrap();
    assert!(!versions.is_empty());
    let group = resolve_with_dependencies(
        &http,
        &versions[0].id,
        "1.21.1",
        Some(crate::manifest::LoaderKind::Fabric),
    )
    .await
    .unwrap();
    assert!(group.iter().any(|entry| entry.project == "sodium"));

    let forge_mod = resolve_slug(
        &http,
        "jei",
        "1.21.1",
        Some(crate::manifest::LoaderKind::Forge),
    )
    .await
    .unwrap();
    let forge_version = fetch(&http, &forge_mod.version_id).await.unwrap();
    assert!(forge_version.loaders.iter().any(|loader| loader == "forge"));
    assert!(forge_version
        .game_versions
        .iter()
        .any(|version| version == "1.21.1"));
}
