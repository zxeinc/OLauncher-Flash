//! Клиент API Modrinth: точная версия мода и её основной файл.

use crate::http::Http;
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

const API_BASE: &str = "https://api.modrinth.com/v2/version";
const PROJECT_BASE: &str = "https://api.modrinth.com/v2/project";
const SEARCH_URL: &str = "https://api.modrinth.com/v2/search";

#[derive(Clone, Debug, Deserialize)]
pub struct SearchHit {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub icon_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SearchResponse {
    #[serde(default)]
    hits: Vec<SearchHit>,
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
    let mut url = format!("{PROJECT_BASE}/{id}/version?game_versions={encoded_mc}");
    if let Some(kind) = loader {
        url.push_str(&format!("&loaders=%5B%22{}%22%5D", kind.as_str()));
    }
    let versions: Vec<Version> = http
        .get_json(&url)
        .await
        .with_context(|| format!("Modrinth: нет версий {slug} для {minecraft}"))?;
    let version = versions
        .into_iter()
        .next()
        .with_context(|| format!("у {slug} нет версии для Minecraft {minecraft}"))?;
    let version_id = version.id.clone();
    let file = version
        .primary_file()
        .with_context(|| format!("у версии {slug} нет файлов"))?;
    Ok(crate::instance::ProfileMod {
        project: slug.to_string(),
        version_id,
        name: title,
        filename: file.filename.clone(),
    })
}

fn percent(value: &str) -> String {
    value
        .chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '.' | '-' | '_' => c.to_string(),
            other => format!("%{:02X}", other as u32),
        })
        .collect()
}

/// Поиск модов под конкретную версию и загрузчик.
pub async fn search(
    http: &Http,
    query: &str,
    minecraft: &str,
    loader: Option<crate::manifest::LoaderKind>,
    limit: usize,
) -> Result<Vec<SearchHit>> {
    let loader_facet = match loader {
        Some(crate::manifest::LoaderKind::Quilt) => "%2C%5B%22categories%3Aquilt%22%5D".to_string(),
        Some(crate::manifest::LoaderKind::Fabric) => {
            "%2C%5B%22categories%3Afabric%22%5D".to_string()
        }
        _ => String::new(),
    };
    let facets = format!(
        "%5B%5B%22project_type%3Amod%22%5D%2C%5B%22versions%3A{}%22%5D{}%5D",
        percent(minecraft),
        loader_facet
    );
    let url = format!(
        "{SEARCH_URL}?query={}&limit={}&index=relevance&facets={}",
        percent(query.trim()),
        limit.clamp(1, 20),
        facets
    );
    let response: SearchResponse = http.get_json(&url).await?;
    Ok(response.hits)
}

struct ProjectInfo {
    slug: String,
    title: String,
}

async fn project_info(http: &Http, project_id: &str) -> Result<ProjectInfo> {
    let value: serde_json::Value = http
        .get_json(&format!("{PROJECT_BASE}/{project_id}"))
        .await?;
    Ok(ProjectInfo {
        slug: value
            .get("slug")
            .and_then(|value| value.as_str())
            .unwrap_or(project_id)
            .to_string(),
        title: value
            .get("title")
            .and_then(|value| value.as_str())
            .unwrap_or(project_id)
            .to_string(),
    })
}

async fn first_compatible_version(
    http: &Http,
    project_id: &str,
    minecraft: &str,
    loader: Option<crate::manifest::LoaderKind>,
) -> Result<Option<String>> {
    let encoded_mc = format!("%5B%22{}%22%5D", percent(minecraft));
    let loaders: Vec<&str> = match loader {
        Some(crate::manifest::LoaderKind::Quilt) => vec!["quilt", "fabric"],
        Some(crate::manifest::LoaderKind::Fabric) => vec!["fabric"],
        _ => vec![],
    };
    let variants: Vec<String> = if loaders.is_empty() {
        vec![format!(
            "{PROJECT_BASE}/{project_id}/version?game_versions={encoded_mc}"
        )]
    } else {
        loaders
            .iter()
            .map(|loader| {
                format!(
                    "{PROJECT_BASE}/{project_id}/version?game_versions={encoded_mc}&loaders=%5B%22{loader}%22%5D"
                )
            })
            .collect()
    };
    for url in variants {
        let versions: Vec<Version> = http.get_json(&url).await.unwrap_or_default();
        if let Some(version) = versions.into_iter().next() {
            return Ok(Some(version.id));
        }
    }
    Ok(None)
}

/// Раскрывает обязательные зависимости выбранной версии мода.
pub async fn resolve_with_dependencies(
    http: &Http,
    version_id: &str,
    minecraft: &str,
    loader: Option<crate::manifest::LoaderKind>,
) -> Result<Vec<crate::instance::ProfileMod>> {
    let mut queue = vec![version_id.to_string()];
    let mut seen_versions = HashSet::new();
    let mut seen_projects = HashSet::new();
    let mut result = Vec::new();

    while let Some(id) = queue.pop() {
        if !seen_versions.insert(id.clone()) {
            continue;
        }
        if result.len() >= 40 {
            bail!("слишком много зависимостей мода");
        }
        let version = fetch(http, &id).await?;
        if !version.project_id.is_empty() && !seen_projects.insert(version.project_id.clone()) {
            continue;
        }
        let info = project_info(http, &version.project_id)
            .await
            .unwrap_or(ProjectInfo {
                slug: version.project_id.clone(),
                title: version.name.clone(),
            });
        let file = version
            .primary_file()
            .with_context(|| format!("у мода {} нет файлов", info.title))?;
        result.push(crate::instance::ProfileMod {
            project: info.slug,
            version_id: version.id.clone(),
            name: info.title,
            filename: file.filename.clone(),
        });

        for dependency in &version.dependencies {
            if dependency.dependency_type != "required" {
                continue;
            }
            let Some(project_id) = dependency.project_id.clone() else {
                continue;
            };
            if seen_projects.contains(&project_id) {
                continue;
            }
            let dependency_version = match dependency.version_id.clone() {
                Some(id) => id,
                None => match first_compatible_version(http, &project_id, minecraft, loader).await?
                {
                    Some(id) => id,
                    None => continue,
                },
            };
            queue.push(dependency_version);
        }
    }
    Ok(result)
}
