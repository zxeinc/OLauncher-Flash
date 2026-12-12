//! Каталог версий Minecraft (только релизы) и ключ выбранной версии.

use crate::manifest::LoaderKind;
use crate::meta::Metadata;
use anyhow::Result;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct VersionSpec {
    pub minecraft: String,
    pub loader: Option<LoaderKind>,
}

impl VersionSpec {
    pub fn vanilla(minecraft: impl Into<String>) -> Self {
        Self {
            minecraft: minecraft.into(),
            loader: None,
        }
    }

    pub fn new(minecraft: impl Into<String>, loader: Option<LoaderKind>) -> Self {
        Self {
            minecraft: minecraft.into(),
            loader,
        }
    }

    /// Стабильный slug для быстрого инстанса этой версии.
    pub fn slug(&self) -> String {
        match self.loader {
            None => format!("quick-{}", self.minecraft),
            Some(kind) => format!("quick-{}-{}", self.minecraft, kind.as_str()),
        }
    }

    pub fn label(&self) -> String {
        match self.loader {
            None => self.minecraft.clone(),
            Some(kind) => format!("{} · {}", self.minecraft, loader_label(kind)),
        }
    }

    pub fn loader_label(&self) -> Option<&'static str> {
        self.loader.map(loader_label)
    }
}

pub fn loader_label(kind: LoaderKind) -> &'static str {
    match kind {
        LoaderKind::Fabric => "Fabric",
        LoaderKind::Quilt => "Quilt",
        LoaderKind::Forge => "Forge",
        LoaderKind::NeoForge => "NeoForge",
        LoaderKind::OptiFine => "OptiFine",
    }
}

#[derive(Clone, Debug)]
pub struct Release {
    pub id: String,
    pub time: Option<String>,
}

/// Все релизы Mojang, новые сверху. Снапшоты и pre/rc отфильтрованы типом.
pub async fn releases(meta: &Metadata) -> Result<Vec<Release>> {
    let manifest = meta.manifest(Duration::from_secs(60 * 60)).await?;
    let mut releases: Vec<Release> = manifest
        .versions
        .into_iter()
        .filter(|version| version.kind == "release")
        .map(|version| Release {
            id: version.id,
            time: None,
        })
        .collect();
    // Манифест уже отсортирован по времени, но подстрахуемся.
    releases.sort_by(|left, right| natural_version_cmp(&left.id, &right.id));
    releases.reverse();
    Ok(releases)
}

/// Сравнение версий вида `1.21.4`, `26.3` без лексикографических ошибок.
fn natural_version_cmp(left: &str, right: &str) -> std::cmp::Ordering {
    let left_parts: Vec<u64> = left
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect();
    let right_parts: Vec<u64> = right
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect();
    left_parts.cmp(&right_parts)
}
