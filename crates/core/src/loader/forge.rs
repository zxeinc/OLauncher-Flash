//! Forge/NeoForge. TODO(M4): скачать installer из maven и выполнить
//! `java -jar installer.jar --installClient`.

use crate::http::Http;
use crate::manifest::PackLoader;
use crate::meta::{Metadata, Version};
use anyhow::{bail, Result};

pub async fn resolve(
    _http: &Http,
    _meta: &Metadata,
    _minecraft: &str,
    loader: &PackLoader,
) -> Result<Version> {
    bail!(
        "загрузчик {} {} пока не поддерживается этой сборкой лаунчера",
        loader.kind.as_str(),
        loader.version
    )
}
