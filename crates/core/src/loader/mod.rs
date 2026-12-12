//! Загрузчики. Fabric/Quilt собираются из meta-profile JSON; Forge/NeoForge
//! запускают installer jar; OptiFine патчит клиент своим patcher-ом.

pub mod fabric;
pub mod forge;
pub mod optifine;

use crate::http::Http;
use crate::manifest::{LoaderKind, PackLoader};
use crate::meta::{Metadata, Version};
use crate::progress::Progress;
use anyhow::{bail, Context, Result};

/// Долгая блокирующая операция (installer или patcher) с проверками отмены
/// до запуска и после завершения. Саму задачу нельзя прервать извне, но
/// pipeline не продолжит установку и не сохранит готовый профиль.
pub(crate) async fn blocking_with_cancel<T, F>(
    progress: &Progress,
    label: &'static str,
    task: F,
) -> Result<T>
where
    F: FnOnce() -> Result<T> + Send + 'static,
    T: Send + 'static,
{
    if progress.is_cancelled() {
        bail!("Операция отменена");
    }
    let result = tokio::task::spawn_blocking(task)
        .await
        .with_context(|| format!("{label}: фоновая задача"))??;
    if progress.is_cancelled() {
        bail!("Операция отменена");
    }
    Ok(result)
}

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
            bail!("Forge/NeoForge разрешаются через installer в pipeline")
        }
        LoaderKind::OptiFine => {
            bail!("OptiFine разрешается из локального installer в pipeline")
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
            let list = value.as_array().context("некорректный ответ Quilt")?;
            let version = |entry: &serde_json::Value| {
                entry
                    .pointer("/loader/version")
                    .and_then(|value| value.as_str())
                    .map(str::to_string)
            };
            list.iter()
                .find(|entry| {
                    version(entry)
                        .map(|value| {
                            let lower = value.to_ascii_lowercase();
                            !lower.contains("beta")
                                && !lower.contains("alpha")
                                && !lower.contains("rc")
                        })
                        .unwrap_or(false)
                })
                .or_else(|| list.first())
                .and_then(version)
                .context("у Quilt нет версии для этого Minecraft")
        }
        LoaderKind::Forge | LoaderKind::NeoForge => forge::latest(http, kind, minecraft).await,
        LoaderKind::OptiFine => {
            bail!("OptiFine ставится из локального installer, а не из каталога")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    #[tokio::test]
    async fn blocking_task_reports_cancel_after_completion() {
        let progress = Progress::silent();
        progress.begin(0, "installer");
        let ran = Arc::new(AtomicBool::new(false));
        let ran_clone = ran.clone();
        let cancel = progress.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(40)).await;
            cancel.cancel();
        });
        let error = blocking_with_cancel(&progress, "test", move || {
            std::thread::sleep(Duration::from_millis(90));
            ran_clone.store(true, Ordering::SeqCst);
            Ok(())
        })
        .await
        .unwrap_err();
        assert!(format!("{error:#}").contains("отменена"), "{error:#}");
        assert!(ran.load(Ordering::SeqCst), "задача должна была выполниться");
    }

    #[tokio::test]
    async fn blocking_task_is_skipped_when_already_cancelled() {
        let progress = Progress::silent();
        progress.begin(0, "installer");
        progress.cancel();
        let ran = Arc::new(AtomicBool::new(false));
        let ran_clone = ran.clone();
        let error = blocking_with_cancel(&progress, "test", move || {
            ran_clone.store(true, Ordering::SeqCst);
            Ok(())
        })
        .await
        .unwrap_err();
        assert!(format!("{error:#}").contains("отменена"), "{error:#}");
        assert!(!ran.load(Ordering::SeqCst), "задача не должна запускаться");
    }
}
