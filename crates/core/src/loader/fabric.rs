//! Fabric и Quilt: официальный profile JSON + слияние с ванилью.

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
    let url = match loader.kind {
        LoaderKind::Fabric => format!(
            "https://meta.fabricmc.net/v2/versions/loader/{minecraft}/{}/profile/json",
            loader.version
        ),
        LoaderKind::Quilt => format!(
            "https://meta.quiltmc.org/v3/versions/loader/{minecraft}/{}/profile/json",
            loader.version
        ),
        _ => bail!("неподдерживаемый загрузчик"),
    };

    let mut profile: Version = http.get_json(&url).await.with_context(|| {
        format!(
            "не удалось получить профиль {} {minecraft}",
            loader.kind.as_str()
        )
    })?;
    if profile.inherits_from.is_none() {
        profile.inherits_from = Some(minecraft.to_string());
    }
    if profile.id.is_empty() {
        profile.id = format!(
            "{}-loader-{}-{minecraft}",
            loader.kind.as_str(),
            loader.version
        );
    }
    if profile.main_class.is_empty() {
        bail!("в профиле загрузчика нет mainClass");
    }
    meta.save_profile(&profile)?;
    meta.resolve(&profile.id).await
}
