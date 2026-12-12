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

/// Свободное место на диске, где лежит (или будет лежать) путь.
pub fn available_space(path: &Path) -> Option<u64> {
    let mut probe = path.to_path_buf();
    while !probe.exists() {
        if !probe.pop() {
            break;
        }
    }
    let target = if probe.as_os_str().is_empty() {
        Path::new(".")
    } else {
        probe.as_path()
    };
    fs2::available_space(target).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_available_space_for_temp_dir() {
        let space = available_space(&std::env::temp_dir()).expect("temp dir is on a real disk");
        assert!(space > 0);
    }
}
