//! Клиент API Modrinth: точная версия мода и её основной файл.

use crate::http::Http;
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::collections::HashMap;

const API_BASE: &str = "https://api.modrinth.com/v2/version";
const PROJECT_BASE: &str = "https://api.modrinth.com/v2/project";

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
