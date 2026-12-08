//! Загрузчики модов. Fabric/Quilt собираются из meta-profile JSON; Forge и
//! NeoForge требуют запуска installer jar (следующий этап).

pub mod fabric;
pub mod forge;

use crate::http::Http;
use crate::manifest::{LoaderKind, PackLoader};
use crate::meta::{Metadata, Version};
use anyhow::{bail, Context, Result};

pub async fn resolve(
    http: &Http,
    meta: &Metadata,
    minecraft: &str,
    loader: &PackLoader,
) -> Result<Version> {
    match loader.kind {
        LoaderKind::Fabric | LoaderKind::Quilt => {
            fabric::resolve(http, meta, minecraft, loader).await
        }
        LoaderKind::Forge | LoaderKind::NeoForge => {
            forge::resolve(http, meta, minecraft, loader).await
        }
    }
}

/// Последняя стабильная версия загрузчика для конкретного Minecraft.
pub async fn latest(http: &Http, kind: LoaderKind, minecraft: &str) -> Result<String> {
    match kind {
        LoaderKind::Fabric => {
            let value: serde_json::Value = http
                .get_json(&format!(
                    "https://meta.fabricmc.net/v2/versions/loader/{minecraft}"
                ))
                .await
                .context("Fabric API не ответил")?;
            let list = value.as_array().context("некорректный ответ Fabric")?;
            list.iter()
                .find(|entry| {
                    entry.pointer("/loader/stable").and_then(|v| v.as_bool()) == Some(true)
                })
                .or_else(|| list.first())
                .and_then(|entry| entry.pointer("/loader/version"))
                .and_then(|value| value.as_str())
                .map(str::to_string)
                .context("у Fabric нет версии для этого Minecraft")
        }
        LoaderKind::Quilt => {
            let value: serde_json::Value = http
                .get_json(&format!(
                    "https://meta.quiltmc.org/v3/versions/loader/{minecraft}"
                ))
                .await
                .context("Quilt Meta не ответил")?;
            value
                .as_array()
                .and_then(|list| list.first())
                .and_then(|entry| entry.pointer("/loader/version"))
                .and_then(|value| value.as_str())
                .map(str::to_string)
                .context("у Quilt нет версии для этого Minecraft")
        }
        LoaderKind::Forge | LoaderKind::NeoForge => {
            bail!("{} пока не поддерживается", kind.as_str())
        }
    }
}
