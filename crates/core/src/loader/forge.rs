//! Forge/NeoForge: installer jar -> version JSON.

use crate::http::Http;
use crate::manifest::{LoaderKind, PackLoader};
use crate::meta::{Metadata, Version};
use crate::progress::Progress;
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::path::Path;
use std::process::Stdio;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub async fn latest(http: &Http, kind: LoaderKind, minecraft: &str) -> Result<String> {
    match kind {
        LoaderKind::Forge => latest_forge(http, minecraft).await,
        LoaderKind::NeoForge => latest_neoforge(http, minecraft).await,
        _ => bail!("{} — не Forge", kind.label()),
    }
}

async fn latest_forge(http: &Http, minecraft: &str) -> Result<String> {
    let value: Value = http
        .get_json("https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json")
        .await
        .context("Forge promotions не ответили")?;
    let promos = value
        .get("promos")
        .and_then(Value::as_object)
        .context("некорректный promotions_slim.json")?;
    for suffix in ["recommended", "latest"] {
        let key = format!("{minecraft}-{suffix}");
        if let Some(version) = promos.get(&key).and_then(Value::as_str) {
            return Ok(version.to_string());
        }
    }
    Err(super::Unavailable(LoaderKind::Forge).into())
}

async fn latest_neoforge(http: &Http, minecraft: &str) -> Result<String> {
    let bytes = http
        .get_bytes("https://maven.neoforged.net/releases/net/neoforged/neoforge/maven-metadata.xml")
        .await
        .context("NeoForge maven metadata не ответил")?;
    let text = String::from_utf8_lossy(&bytes);
    let versions = text
        .split("<version>")
        .skip(1)
        .filter_map(|chunk| chunk.split("</version>").next())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>();
    anyhow::ensure!(!versions.is_empty(), "Пустой каталог NeoForge");
    let prefix = neoforge_prefix(minecraft);
    let mut matches: Vec<&str> = versions
        .into_iter()
        .filter(|value| value.starts_with(&prefix))
        .collect();
    matches.sort_by(|left, right| version_cmp(left, right));
    matches
        .pop()
        .map(str::to_string)
        .context(super::Unavailable(LoaderKind::NeoForge))
}

fn neoforge_prefix(minecraft: &str) -> String {
    if minecraft == "1.20.1" {
        return "47.1.".to_string();
    }
    let Some(stripped) = minecraft.strip_prefix("1.") else {
        return if minecraft.split('.').count() == 2 {
            format!("{minecraft}.0.")
        } else {
            format!("{minecraft}.")
        };
    };
    let mut parts = stripped.split('.');
    let major = parts.next().unwrap_or(stripped);
    let minor = parts.next().unwrap_or("0");
    format!("{major}.{minor}.")
}

pub(super) fn version_cmp(left: &str, right: &str) -> std::cmp::Ordering {
    let parse = |value: &str| {
        value
            .split(|c: char| !c.is_ascii_digit())
            .filter(|part| !part.is_empty())
            .map(|part| part.parse::<u64>().unwrap_or(0))
            .collect::<Vec<_>>()
    };
    parse(left).cmp(&parse(right))
}

/// Скачивает и запускает installer, затем возвращает merged version JSON.
pub async fn resolve(
    http: &Http,
    meta: &Metadata,
    minecraft: &str,
    loader: &PackLoader,
    java: &Path,
    game_dir: &Path,
    progress: &Progress,
) -> Result<Version> {
    if progress.is_cancelled() {
        bail!("Операция отменена");
    }
    let (url, filename) = installer_url(loader, minecraft);
    let cache = game_dir.join(".okruga").join("installers");
    std::fs::create_dir_all(&cache)?;
    let installer = cache.join(&filename);
    if !installer.is_file() {
        let bytes = http.get_bytes(&url).await?;
        if progress.is_cancelled() {
            bail!("Операция отменена");
        }
        std::fs::write(&installer, bytes)
            .with_context(|| format!("не удалось записать {}", installer.display()))?;
    }

    let java = java.to_path_buf();
    let game = game_dir.to_path_buf();
    let installer_copy = installer.clone();
    ensure_launcher_profiles(game_dir)?;
    let output = crate::loader::blocking_with_cancel(
        progress,
        "installer Forge прерван",
        move || run_installer(&java, &game, &installer_copy),
    )
    .await?;
    if !output.is_empty() {
        log::debug!("Forge installer: {output}");
    }

    let id = find_forge_version(game_dir, minecraft, loader).with_context(|| {
        format!(
            "installer {} не создал version JSON в {}",
            loader.kind.label(),
            game_dir.join("versions").display()
        )
    })?;
    let path = game_dir
        .join("versions")
        .join(&id)
        .join(format!("{id}.json"));
    let bytes =
        std::fs::read(&path).with_context(|| format!("не удалось прочитать {}", path.display()))?;
    let profile: Version = serde_json::from_slice(&bytes)
        .with_context(|| format!("некорректный version JSON {}", path.display()))?;
    meta.save_profile(&profile)?;
    let version = meta.resolve(&profile.id).await?;
    if progress.is_cancelled() {
        bail!("Операция отменена");
    }
    Ok(version)
}

fn matching_profile(name: &str, minecraft: &str, loader: &PackLoader) -> bool {
    let name = name.to_ascii_lowercase();
    let version = loader
        .version
        .strip_prefix(&format!("{minecraft}-"))
        .unwrap_or(&loader.version)
        .to_ascii_lowercase();
    match loader.kind {
        LoaderKind::Forge => {
            name.starts_with(&format!("{minecraft}-forge"))
                && (name.ends_with(&format!("-{version}"))
                    || name.ends_with(&format!("-{version}-{minecraft}")))
        }
        LoaderKind::NeoForge => {
            name == format!("neoforge-{version}")
                || name == format!("{minecraft}-neoforge-{version}")
        }
        _ => false,
    }
}

fn find_forge_version(game_dir: &Path, minecraft: &str, loader: &PackLoader) -> Option<String> {
    let entries = std::fs::read_dir(game_dir.join("versions")).ok()?;
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !matching_profile(&name, minecraft, loader) {
            continue;
        }
        let path = entry.path().join(format!("{name}.json"));
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        let Ok(profile) = serde_json::from_slice::<Version>(&bytes) else {
            continue;
        };
        if profile.id == name
            && profile
                .inherits_from
                .as_deref()
                .is_none_or(|mc| mc == minecraft)
        {
            return Some(name);
        }
    }
    None
}

fn installer_url(loader: &PackLoader, minecraft: &str) -> (String, String) {
    match loader.kind {
        LoaderKind::Forge => {
            let full = if loader.version.starts_with(minecraft) {
                loader.version.clone()
            } else {
                format!("{minecraft}-{}", loader.version)
            };
            let file = format!("forge-{full}-installer.jar");
            (
                format!("https://maven.minecraftforge.net/net/minecraftforge/forge/{full}/{file}"),
                file,
            )
        }
        LoaderKind::NeoForge => {
            let file = format!("neoforge-{}-installer.jar", loader.version);
            (
                format!(
                    "https://maven.neoforged.net/releases/net/neoforged/neoforge/{}/{file}",
                    loader.version
                ),
                file,
            )
        }
        _ => unreachable!(),
    }
}

/// Forge installer проверяет наличие launcher_profiles.json.
fn ensure_launcher_profiles(game_dir: &Path) -> Result<()> {
    let path = game_dir.join("launcher_profiles.json");
    if path.is_file() {
        return Ok(());
    }
    std::fs::create_dir_all(game_dir)?;
    std::fs::write(
        &path,
        b"{\n  \"profiles\": {},\n  \"settings\": {},\n  \"version\": 3\n}\n",
    )
    .with_context(|| format!("не удалось записать {}", path.display()))?;
    Ok(())
}

fn run_installer(java: &Path, game_dir: &Path, installer: &Path) -> Result<String> {
    let mut command = std::process::Command::new(java);
    command
        .arg("-jar")
        .arg(installer)
        .arg("--installClient")
        .arg(game_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command
        .output()
        .with_context(|| format!("не удалось запустить installer {}", installer.display()))?;
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    if !output.status.success() {
        let tail = text
            .lines()
            .rev()
            .take(12)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n");
        bail!(
            "installer {} завершился с кодом {}:\n{tail}",
            installer.display(),
            output.status
        );
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forge_profile_matches_the_requested_loader_and_version() {
        let forge = PackLoader {
            kind: LoaderKind::Forge,
            version: "52.1.22".into(),
        };
        let neo = PackLoader {
            kind: LoaderKind::NeoForge,
            version: "21.1.269".into(),
        };
        assert!(matching_profile("1.21.1-forge-52.1.22", "1.21.1", &forge));
        assert!(matching_profile("neoforge-21.1.269", "1.21.1", &neo));
        assert!(!matching_profile("1.21.1-forge-52.1.22", "1.21", &forge));
        assert!(!matching_profile("1.21.1-forge-52.1.22", "1.21.1", &neo));
        assert!(!matching_profile("1.21.1-forge-52.1.2", "1.21.1", &forge));
    }

    #[test]
    fn neoforge_prefix_matches_minor() {
        assert_eq!(neoforge_prefix("26.1"), "26.1.0.");
        assert_eq!(neoforge_prefix("26.1.2"), "26.1.2.");
        assert_eq!(neoforge_prefix("1.21.1"), "21.1.");
        assert_eq!(neoforge_prefix("1.21"), "21.0.");
        assert_eq!(neoforge_prefix("1.20.1"), "47.1.");
    }

    #[test]
    fn forge_installer_url() {
        let loader = PackLoader {
            kind: LoaderKind::Forge,
            version: "52.1.20".to_string(),
        };
        let (url, file) = installer_url(&loader, "1.21.1");
        assert!(url.ends_with("/1.21.1-52.1.20/forge-1.21.1-52.1.20-installer.jar"));
        assert_eq!(file, "forge-1.21.1-52.1.20-installer.jar");
    }

    #[test]
    fn neoforge_installer_url() {
        let loader = PackLoader {
            kind: LoaderKind::NeoForge,
            version: "21.1.268".to_string(),
        };
        let (url, file) = installer_url(&loader, "1.21.1");
        assert!(url.ends_with("/21.1.268/neoforge-21.1.268-installer.jar"));
        assert_eq!(file, "neoforge-21.1.268-installer.jar");
    }

    #[tokio::test]
    async fn canceled_before_installer_does_not_touch_disk() {
        let dir = std::env::temp_dir().join(format!(
            "okruga-forge-cancel-{}-{}",
            std::process::id(),
            crate::hashes::now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let http = Http::new().unwrap();
        let meta = Metadata::new(http.clone(), dir.join("meta"));
        let progress = Progress::silent();
        progress.begin(0, "installer");
        progress.cancel();
        let loader = PackLoader {
            kind: LoaderKind::Forge,
            version: "52.1.20".to_string(),
        };
        let game = dir.join("game");
        let error = resolve(
            &http,
            &meta,
            "1.21.1",
            &loader,
            &dir.join("java.exe"),
            &game,
            &progress,
        )
        .await
        .unwrap_err();
        assert!(format!("{error:#}").contains("отменена"), "{error:#}");
        assert!(!game.join(".okruga").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
