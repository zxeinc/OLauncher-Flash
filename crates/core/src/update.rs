//! Проверка новых релизов лаунчера на GitHub.

use crate::http::Http;
use anyhow::{bail, Context, Result};

#[derive(Clone, Debug)]
pub struct UpdateInfo {
    pub version: String,
    pub url: String,
    pub title: String,
}

pub async fn check_github(http: &Http, repo: &str, current: &str) -> Result<Option<UpdateInfo>> {
    let repo = repo.trim().trim_matches('/');
    if repo.split('/').count() != 2
        || !repo
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
    {
        bail!("репозиторий должен быть в формате владелец/имя");
    }
    let value: serde_json::Value = http
        .get_json(&format!(
            "https://api.github.com/repos/{repo}/releases/latest"
        ))
        .await
        .with_context(|| format!("не удалось проверить релизы {repo}"))?;
    let tag = value
        .get("tag_name")
        .and_then(|value| value.as_str())
        .context("в релизе GitHub нет tag_name")?;
    let version = tag.trim_start_matches('v').to_string();
    if !is_newer(&version, current) {
        return Ok(None);
    }
    Ok(Some(UpdateInfo {
        version,
        url: value
            .get("html_url")
            .and_then(|value| value.as_str())
            .unwrap_or("https://github.com")
            .to_string(),
        title: value
            .get("name")
            .and_then(|value| value.as_str())
            .unwrap_or(tag)
            .to_string(),
    }))
}

fn is_newer(candidate: &str, current: &str) -> bool {
    compare(candidate, current) == std::cmp::Ordering::Greater
}

fn compare(left: &str, right: &str) -> std::cmp::Ordering {
    let parse = |value: &str| -> Vec<u64> {
        value
            .split(|c: char| !c.is_ascii_digit())
            .filter(|part| !part.is_empty())
            .map(|part| part.parse().unwrap_or(0))
            .collect()
    };
    parse(left).cmp(&parse(right))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_numerically() {
        assert!(is_newer("0.2.0", "0.1.9"));
        assert!(is_newer("1.0.0", "0.99.0"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.2.0"));
    }
}
