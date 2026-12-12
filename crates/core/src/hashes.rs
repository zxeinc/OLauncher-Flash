//! Хэши, maven-координаты и безопасные имена файлов.

use sha1::Digest;
use std::fs::File;
use std::io::Read;
use std::path::Path;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum HashKind {
    Sha1,
    Sha256,
    Sha512,
}

impl HashKind {
    pub fn from_hex_len(len: usize) -> Option<Self> {
        match len {
            40 => Some(Self::Sha1),
            64 => Some(Self::Sha256),
            128 => Some(Self::Sha512),
            _ => None,
        }
    }

    pub fn hex_len(self) -> usize {
        match self {
            Self::Sha1 => 40,
            Self::Sha256 => 64,
            Self::Sha512 => 128,
        }
    }
}

pub fn sha1_hex(data: &[u8]) -> String {
    hex::encode(sha1::Sha1::digest(data))
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex::encode(sha2::Sha256::digest(data))
}

pub fn sha512_hex(data: &[u8]) -> String {
    hex::encode(sha2::Sha512::digest(data))
}

/// Git blob SHA-1 для содержимого (как в GitHub tree API).
pub fn git_blob_sha1_hex(data: &[u8]) -> String {
    let mut hasher = sha1::Sha1::new();
    hasher.update(format!("blob {}\0", data.len()).as_bytes());
    hasher.update(data);
    hex::encode(hasher.finalize())
}

/// Git blob SHA-1 файла: `sha1("blob <size>\0" + bytes)`.
pub fn git_blob_sha1(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    let mut hasher = sha1::Sha1::new();
    hasher.update(format!("blob {length}\0").as_bytes());
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Потоковый хэш файла. Используется для проверки уже лежащих файлов там, где
/// это действительно нужно (моды, кэш метаданных), а не для всех ассетов.
pub fn hash_file(path: &Path, kind: HashKind) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut buffer = [0u8; 64 * 1024];
    match kind {
        HashKind::Sha1 => digest_file::<sha1::Sha1>(&mut file, &mut buffer),
        HashKind::Sha256 => digest_file::<sha2::Sha256>(&mut file, &mut buffer),
        HashKind::Sha512 => digest_file::<sha2::Sha512>(&mut file, &mut buffer),
    }
}

fn digest_file<D: Digest>(file: &mut File, buffer: &mut [u8]) -> std::io::Result<String> {
    let mut hasher = D::new();
    loop {
        let count = file.read(buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// `group:artifact:version[:classifier]` -> путь внутри maven-репозитория.
pub fn maven_path(coordinate: &str) -> Option<String> {
    let parts: Vec<&str> = coordinate.split(':').collect();
    if parts.len() < 3 || parts[0].is_empty() || parts[1].is_empty() {
        return None;
    }
    let group = parts[0].replace('.', "/");
    let artifact = parts[1];
    let version = parts[2];
    let classifier = parts
        .get(3)
        .filter(|value| !value.is_empty())
        .map(|value| format!("-{value}"))
        .unwrap_or_default();
    Some(format!(
        "{group}/{artifact}/{version}/{artifact}-{version}{classifier}.jar"
    ))
}

/// Координата без классификатора — ключ для слияния библиотек.
pub fn maven_key(coordinate: &str) -> String {
    coordinate.split(':').take(3).collect::<Vec<_>>().join(":")
}

/// Безопасное имя файла/папки: только ASCII, без переходов по каталогам.
pub fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ' ' | '(' | ')') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.').to_string();
    if trimmed.is_empty() {
        "instance".to_string()
    } else {
        trimmed.chars().take(48).collect()
    }
}

pub fn offline_uuid(name: &str) -> String {
    let digest = md5::Md5::digest(format!("OfflinePlayer:{name}").as_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest);
    bytes[6] = (bytes[6] & 0x0f) | 0x30;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = hex::encode(bytes);
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maven_paths() {
        assert_eq!(
            maven_path("org.ow2.asm:asm:9.10.1").unwrap(),
            "org/ow2/asm/asm/9.10.1/asm-9.10.1.jar"
        );
        assert_eq!(
            maven_path("org.lwjgl:lwjgl:3.4.3:natives-windows").unwrap(),
            "org/lwjgl/lwjgl/3.4.3/lwjgl-3.4.3-natives-windows.jar"
        );
        assert!(maven_path("broken").is_none());
    }

    #[test]
    fn offline_uuid_is_stable() {
        let uuid = offline_uuid("Notch");
        assert_eq!(uuid, offline_uuid("Notch"));
        assert_eq!(uuid.len(), 36);
        assert_eq!(uuid.as_bytes()[14], b'3');
    }

    #[test]
    fn safe_names_strip_paths() {
        assert_eq!(safe_name("../../evil"), "_.._evil");
        assert_eq!(safe_name(""), "instance");
    }

    #[test]
    fn git_blob_sha1_matches_git_vectors() {
        assert_eq!(
            git_blob_sha1_hex(b""),
            "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391"
        );
        assert_eq!(
            git_blob_sha1_hex(b"hello\n"),
            "ce013625030ba8dba906f756967f9e9ca394464a"
        );
        let path =
            std::env::temp_dir().join(format!("okruga-git-blob-test-{}.bin", std::process::id()));
        std::fs::write(&path, b"hello\n").unwrap();
        assert_eq!(git_blob_sha1(&path).unwrap(), git_blob_sha1_hex(b"hello\n"));
        let _ = std::fs::remove_file(&path);
    }
}
