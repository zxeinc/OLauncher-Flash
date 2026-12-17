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

#[derive(Debug)]
pub struct Unavailable(pub LoaderKind);
impl std::fmt::Display for Unavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Для этой версии Minecraft нет {}", self.0.label())
    }
}
impl std::error::Error for Unavailable {}

fn select_meta(kind: LoaderKind, mc: &str, status: u16, bytes: &[u8]) -> Result<String> {
    if matches!(
        (kind, status),
        (LoaderKind::Fabric, 400) | (LoaderKind::Quilt, 404)
    ) {
        return Err(Unavailable(kind).into());
    }
    anyhow::ensure!(status == 200, "{} HTTP {status}", kind.label());
    let list: Vec<serde_json::Value> = serde_json::from_slice(bytes)?;
    if list.is_empty() {
        return Err(Unavailable(kind).into());
    }
    list.iter()
        .filter_map(|row| {
            if row
                .pointer("/intermediary/version")
                .and_then(|v| v.as_str())
                .is_some_and(|id| id != mc && !(kind == LoaderKind::Fabric && id == "0.0.0"))
            {
                return None;
            }
            let version = row.pointer("/loader/version")?.as_str()?.trim();
            if version.is_empty() {
                return None;
            }
            let stable = row
                .pointer("/loader/stable")
                .and_then(|v| v.as_bool())
                .unwrap_or_else(|| version.chars().all(|c| c.is_ascii_digit() || c == '.'));
            Some((stable, version))
        })
        .max_by(|a, b| a.0.cmp(&b.0).then_with(|| forge::version_cmp(a.1, b.1)))
        .map(|(_, v)| v.to_owned())
        .context("Некорректный ответ каталога")
}

pub async fn latest(http: &Http, kind: LoaderKind, minecraft: &str) -> Result<String> {
    match kind {
        LoaderKind::Fabric | LoaderKind::Quilt => {
            let base = if kind == LoaderKind::Fabric {
                "https://meta.fabricmc.net/v2"
            } else {
                "https://meta.quiltmc.org/v3"
            };
            let (status, bytes) = http
                .get_with_status(&format!("{base}/versions/loader/{minecraft}"), None)
                .await?;
            select_meta(kind, minecraft, status, &bytes)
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
    #[test]
    fn exact_meta_release_and_status() {
        let modern = br#"[{"loader":{"version":"0.20.1"},"intermediary":{"version":"0.0.0"}}]"#;
        assert_eq!(
            select_meta(LoaderKind::Fabric, "26.4", 200, modern).unwrap(),
            "0.20.1"
        );
        let rows=br#"[{"loader":{"version":"0.9.9"}},{"loader":{"version":"0.30.0-beta.1"}},{"loader":{"version":"0.10.1"}},{"loader":{"version":"1.0.0"},"intermediary":{"version":"1.21.1"}}]"#;
        assert_eq!(
            select_meta(LoaderKind::Quilt, "1.21", 200, rows).unwrap(),
            "0.10.1"
        );
        assert!(select_meta(LoaderKind::Fabric, "1.12", 400, b"")
            .unwrap_err()
            .is::<Unavailable>());
        assert!(select_meta(LoaderKind::Quilt, "1.12", 404, b"")
            .unwrap_err()
            .is::<Unavailable>());
        assert!(!select_meta(LoaderKind::Quilt, "1.12", 503, b"")
            .unwrap_err()
            .is::<Unavailable>());
    }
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
