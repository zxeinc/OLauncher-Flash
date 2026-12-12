//! Ассеты Minecraft: индекс и objects.

use crate::hashes::HashKind;
use crate::http::{FileSpec, Hash, Http};
use crate::meta::model::Version;
use crate::progress::Progress;
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;

const RESOURCES_BASE: &str = "https://resources.download.minecraft.net";

#[derive(Debug, Deserialize)]
struct AssetIndexFile {
    #[serde(default)]
    objects: HashMap<String, AssetObject>,
}

#[derive(Debug, Deserialize)]
struct AssetObject {
    hash: String,
    size: u64,
}

/// Скачивает индекс ассетов и все объекты. Уже лежащие файлы проверяются по
/// размеру и SHA-1; несовпавшие перекачиваются.
pub async fn ensure(
    http: &Http,
    version: &Version,
    assets_dir: &Path,
    progress: &Progress,
) -> Result<()> {
    let Some(index_ref) = &version.asset_index else {
        // Очень старые версии без индекса: запуск возможен, но без звуков.
        return Ok(());
    };
    if index_ref.url.is_empty() {
        bail!("в метаданных нет ссылки на asset index");
    }

    let indexes_dir = assets_dir.join("indexes");
    let index_path = indexes_dir.join(format!("{}.json", index_ref.id));
    let index_spec = FileSpec::new(index_ref.url.clone())
        .size(index_ref.size)
        .hash(Hash::maybe(HashKind::Sha1, index_ref.sha1.clone()));
    http.download(&index_spec, &index_path, &Progress::silent())
        .await?;

    let bytes = std::fs::read(&index_path)
        .with_context(|| format!("не удалось прочитать {}", index_path.display()))?;
    let index: AssetIndexFile =
        serde_json::from_slice(&bytes).context("некорректный asset index")?;

    let objects_dir = assets_dir.join("objects");
    let total: u64 = index.objects.values().map(|object| object.size).sum();
    progress.set_total(total);

    let items = index
        .objects
        .into_values()
        .filter_map(|object| {
            if object.hash.len() != 40 || !object.hash.bytes().all(|byte| byte.is_ascii_hexdigit())
            {
                return None;
            }
            let prefix = object.hash.get(..2)?;
            let path = objects_dir.join(prefix).join(&object.hash);
            let spec = FileSpec::new(format!("{RESOURCES_BASE}/{prefix}/{}", object.hash))
                .size(Some(object.size))
                .hash(Hash::maybe(HashKind::Sha1, Some(object.hash.clone())));
            Some((spec, path))
        })
        .collect();

    http.download_many(items, 16, progress).await
}
