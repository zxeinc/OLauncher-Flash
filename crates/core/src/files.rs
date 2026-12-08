//! Чтение JSON-файлов, которые мог сохранить Блокнот с BOM.

use serde::de::DeserializeOwned;
use std::path::Path;

const BOM: &[u8] = &[0xEF, 0xBB, 0xBF];

pub fn strip_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(BOM).unwrap_or(bytes)
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(strip_bom(&bytes)).ok()
}
