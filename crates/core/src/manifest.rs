//! Манифест сборки сервера (`okruga.json`).
//!
//! Формат совместим с текущим OLauncher. Манифест маленький, строго
//! валидируется и хэшируется, чтобы обновление сборки нельзя было незаметно
//! подменить.

use crate::hashes::sha256_hex;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

pub const MAX_PACK_BYTES: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoaderKind {
    Fabric,
    Quilt,
    Forge,
    NeoForge,
}

impl LoaderKind {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "fabric" => Some(Self::Fabric),
            "quilt" => Some(Self::Quilt),
            "forge" => Some(Self::Forge),
            "neoforge" => Some(Self::NeoForge),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fabric => "fabric",
            Self::Quilt => "quilt",
            Self::Forge => "forge",
            Self::NeoForge => "neoforge",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PackLoader {
    #[serde(rename = "type")]
    pub kind: LoaderKind,
    pub version: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PackMod {
    pub name: String,
    #[serde(rename = "versionId")]
    pub version_id: String,
    #[serde(default)]
    pub release: String,
}

impl PackMod {
    pub fn release(&self) -> &str {
        if self.release.is_empty() {
            &self.version_id
        } else {
            &self.release
        }
    }
}

#[derive(Clone, Debug)]
pub struct Pack {
    pub revision: u64,
    pub minecraft: String,
    pub server: String,
    pub loader: Option<PackLoader>,
    pub mods: Vec<PackMod>,
    pub raw: Value,
    /// SHA-256 содержимого без поля `server`. Смена адреса сервера не
    /// считается новой сборкой.
    pub identity: String,
}

impl Pack {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let bytes = crate::files::strip_bom(bytes);
        if bytes.len() > MAX_PACK_BYTES {
            bail!("манифест больше {} КиБ", MAX_PACK_BYTES / 1024);
        }
        let raw: Value = serde_json::from_slice(bytes).context("манифест не является JSON")?;
        let object = raw
            .as_object()
            .context("манифест должен быть JSON-объектом")?;

        let revision = object
            .get("revision")
            .and_then(Value::as_u64)
            .context("в манифесте нет положительной revision")?;
        if revision == 0 {
            bail!("revision должна быть положительной");
        }

        let minecraft = object
            .get("minecraft")
            .and_then(Value::as_str)
            .context("в манифесте нет строки minecraft")?
            .trim()
            .to_string();
        if !valid_version(&minecraft) {
            bail!("некорректная версия Minecraft: {minecraft}");
        }

        let server = match object.get("server") {
            None => String::new(),
            Some(Value::String(value)) => value.trim().to_string(),
            Some(_) => bail!("поле server должно быть строкой"),
        };
        if !valid_server(&server) {
            bail!("некорректный адрес сервера: {server}");
        }

        let loader = match object.get("loader") {
            None | Some(Value::Null) => None,
            Some(Value::Object(loader)) => {
                let kind = loader
                    .get("type")
                    .and_then(Value::as_str)
                    .and_then(LoaderKind::parse)
                    .context("неизвестный тип загрузчика")?;
                let version = loader
                    .get("version")
                    .and_then(Value::as_str)
                    .context("у загрузчика нет version")?
                    .trim()
                    .to_string();
                if !valid_version(&version) {
                    bail!("некорректная версия загрузчика: {version}");
                }
                Some(PackLoader { kind, version })
            }
            Some(_) => bail!("поле loader должно быть объектом"),
        };

        let mods_value = object
            .get("mods")
            .and_then(Value::as_array)
            .context("в манифесте нет массива mods")?;
        if mods_value.len() > 100 {
            bail!("слишком много модов в манифесте");
        }
        if !mods_value.is_empty() && loader.is_none() {
            bail!("моды есть, а загрузчик не указан");
        }

        let mut mods = Vec::with_capacity(mods_value.len());
        let mut versions = HashSet::new();
        let mut names = HashSet::new();
        for item in mods_value {
            let item = item.as_object().context("мод должен быть объектом")?;
            let name = item
                .get("name")
                .and_then(Value::as_str)
                .context("у мода нет name")?
                .trim()
                .to_string();
            let version_id = item
                .get("versionId")
                .and_then(Value::as_str)
                .context("у мода нет versionId")?
                .to_string();
            let release = item
                .get("release")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if name.is_empty() || name.chars().count() > 120 {
                bail!("некорректное имя мода");
            }
            if !valid_mod_id(&version_id) {
                bail!("некорректный versionId мода {name}");
            }
            if release.chars().count() > 80 {
                bail!("слишком длинное поле release у мода {name}");
            }
            if !versions.insert(version_id.clone()) {
                bail!("мод {version_id} указан дважды");
            }
            if !names.insert(name.to_lowercase()) {
                bail!("мод {name} указан дважды");
            }
            mods.push(PackMod {
                name,
                version_id,
                release,
            });
        }

        let mut identity_object = object.clone();
        identity_object.remove("server");
        let canonical = serde_json::to_vec(&Value::Object(identity_object))?;

        Ok(Self {
            revision,
            minecraft,
            server,
            loader,
            mods,
            raw,
            identity: sha256_hex(&canonical),
        })
    }

    /// Адрес сервера: из манифеста, иначе запасной адрес сервера.
    pub fn server_address<'a>(&'a self, fallback: &'a str) -> &'a str {
        if self.server.is_empty() {
            fallback
        } else {
            &self.server
        }
    }
}

fn valid_version(value: &str) -> bool {
    let count = value.chars().count();
    (1..=80).contains(&count)
        && value
            .chars()
            .next()
            .map(|c| c.is_ascii_alphanumeric())
            .unwrap_or(false)
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
}

fn valid_mod_id(value: &str) -> bool {
    let count = value.chars().count();
    (1..=32).contains(&count) && value.chars().all(|c| c.is_ascii_alphanumeric())
}

fn valid_server(value: &str) -> bool {
    if value.is_empty() {
        return true;
    }
    let (host, port, bracketed) = if let Some(rest) = value.strip_prefix('[') {
        let Some((host, tail)) = rest.split_once(']') else {
            return false;
        };
        if host.is_empty() || !host.chars().all(|c| c.is_ascii_hexdigit() || c == ':') {
            return false;
        }
        let port = if tail.is_empty() {
            None
        } else if let Some(port) = tail.strip_prefix(':') {
            Some(port)
        } else {
            return false;
        };
        (host, port, true)
    } else if let Some((host, port)) = value.rsplit_once(':') {
        if host.contains(':') {
            return false;
        }
        (host, Some(port), false)
    } else {
        (value, None, false)
    };

    if host.is_empty() {
        return false;
    }
    if !bracketed
        && !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
        return false;
    }
    if let Some(port) = port {
        if port.is_empty()
            || port.len() > 5
            || !port.chars().all(|c| c.is_ascii_digit())
            || port
                .parse::<u32>()
                .map(|port| port == 0 || port > 65535)
                .unwrap_or(true)
        {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = r#"{
        "revision": 3,
        "minecraft": "26.3",
        "server": "bobik.sos-al.net",
        "loader": {"type": "fabric", "version": "0.20.1"},
        "mods": [{"name": "Fabric API", "versionId": "abc123", "release": "0.100.0"}]
    }"#;

    #[test]
    fn parses_valid_pack() {
        let pack = Pack::parse(BASE.as_bytes()).unwrap();
        assert_eq!(pack.revision, 3);
        assert_eq!(pack.minecraft, "26.3");
        assert_eq!(pack.loader.as_ref().unwrap().kind, LoaderKind::Fabric);
        assert_eq!(pack.mods.len(), 1);
    }

    #[test]
    fn server_does_not_affect_identity() {
        let a = Pack::parse(BASE.as_bytes()).unwrap();
        let b = Pack::parse(
            BASE.replace("bobik.sos-al.net", "play.example.net:25566")
                .as_bytes(),
        )
        .unwrap();
        assert_eq!(a.identity, b.identity);
    }

    #[test]
    fn rejects_mods_without_loader() {
        let text = r#"{"revision":1,"minecraft":"1.21","mods":[{"name":"X","versionId":"a1"}]}"#;
        assert!(Pack::parse(text.as_bytes()).is_err());
    }

    #[test]
    fn rejects_bad_server() {
        for server in ["http://x", "a:b:1", "host:0", "host:99999", "[zz]:25565"] {
            let text =
                format!(r#"{{"revision":1,"minecraft":"1.21","server":"{server}","mods":[]}}"#);
            assert!(Pack::parse(text.as_bytes()).is_err(), "{server}");
        }
    }

    #[test]
    fn accepts_ipv6_and_ports() {
        for server in ["[::1]:25565", "play.example.net", "a-b.c:25565"] {
            let text =
                format!(r#"{{"revision":1,"minecraft":"1.21","server":"{server}","mods":[]}}"#);
            assert!(Pack::parse(text.as_bytes()).is_ok(), "{server}");
        }
    }
}
