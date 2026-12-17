//! OptiFine: локальный installer jar -> patched jar, launchwrapper и version JSON.
//!
//! Официальный установщик OptiFine рисует GUI и не имеет надёжного headless-
//! режима, поэтому используем тот же путь, что и другие лаунчеры: запускаем
//! `optifine.Patcher` из installer jar и сами собираем version JSON.

use crate::http::{FileSpec, Hash};
use crate::meta::model::{Argument, Arguments, Download, Library, LibraryDownloads, Version};
use crate::meta::Metadata;
use crate::progress::Progress;
use anyhow::{bail, Context, Result};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use zip::ZipArchive;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const LAUNCHWRAPPER_URL: &str =
    "https://libraries.minecraft.net/net/minecraft/launchwrapper/1.12/launchwrapper-1.12.jar";

#[derive(Clone, Debug)]
pub struct Installer {
    pub path: PathBuf,
    pub minecraft: String,
    pub edition: String,
    pub release: String,
    /// Например `HD_U_J1`.
    pub edition_release: String,
    /// Версия launchwrapper-of из installer jar, если он там есть.
    pub launchwrapper: Option<String>,
}

impl Installer {
    pub fn id(&self) -> String {
        format!("{}-OptiFine_{}", self.minecraft, self.edition_release)
    }

    pub fn optifine_version(&self) -> String {
        format!("{}_{}", self.minecraft, self.edition_release)
    }
}

/// Читает version-поля из `net/optifine/Config.class` или из имени файла.
pub fn inspect(path: &Path) -> Result<Installer> {
    let file = std::fs::File::open(path)
        .with_context(|| format!("не удалось открыть OptiFine installer {}", path.display()))?;
    let mut archive = ZipArchive::new(file)
        .with_context(|| format!("некорректный zip OptiFine installer {}", path.display()))?;

    let mut config = None;
    for name in [
        "net/optifine/Config.class",
        "Config.class",
        "notch/net/optifine/Config.class",
    ] {
        if let Ok(mut entry) = archive.by_name(name) {
            let mut bytes = Vec::new();
            entry
                .read_to_end(&mut bytes)
                .with_context(|| format!("не удалось прочитать {name}"))?;
            config = Some(bytes);
            break;
        }
    }

    let launchwrapper = archive
        .by_name("launchwrapper-of.txt")
        .ok()
        .and_then(|mut entry| {
            let mut text = String::new();
            entry.read_to_string(&mut text).ok()?;
            let version = text.trim().to_string();
            (!version.is_empty()).then_some(version)
        });

    let from_class = config.as_deref().and_then(parse_config);
    let from_name = parse_filename(path);
    let (minecraft, edition, release) = match (from_class, from_name) {
        (Some(fields), _) => fields,
        (None, Some(fields)) => fields,
        (None, None) => bail!(
            "не удалось определить версию OptiFine в {}; это точно официальный installer?",
            path.display()
        ),
    };
    let edition_release = format!("{edition}_{release}");
    Ok(Installer {
        path: path.to_path_buf(),
        minecraft,
        edition,
        release,
        edition_release,
        launchwrapper,
    })
}

fn parse_filename(path: &Path) -> Option<(String, String, String)> {
    let name = path.file_name()?.to_str()?.trim_end_matches(".jar");
    let parts: Vec<&str> = name
        .strip_prefix("preview_")
        .unwrap_or(name)
        .split('_')
        .collect();
    if parts.len() < 4 || !parts[0].eq_ignore_ascii_case("OptiFine") {
        return None;
    }
    let minecraft = parts[1].to_string();
    let release = parts.last()?.to_string();
    let edition = parts[2..parts.len() - 1].join("_");
    if minecraft.is_empty() || edition.is_empty() || release.is_empty() {
        return None;
    }
    Some((minecraft, edition, release))
}

/// Минимальный парсер class-файла: только ConstantValue-поля.
fn parse_config(data: &[u8]) -> Option<(String, String, String)> {
    let mut reader = Reader { data, pos: 0 };
    if reader.u32()? != 0xCAFE_BABE {
        return None;
    }
    let _minor = reader.u16()?;
    let _major = reader.u16()?;
    let count = reader.u16()? as usize;
    let mut pool = vec![Cp::Other];
    let mut index = 1;
    while index < count {
        let tag = reader.u8()?;
        let entry = match tag {
            1 => {
                let len = reader.u16()? as usize;
                Cp::Utf8(String::from_utf8_lossy(reader.bytes(len)?).into_owned())
            }
            3 | 4 => {
                reader.bytes(4)?;
                Cp::Other
            }
            5 | 6 => {
                reader.bytes(8)?;
                index += 1;
                Cp::Other
            }
            7 | 8 | 16 | 19 | 20 => {
                let value = reader.u16()?;
                if tag == 8 {
                    Cp::String(value)
                } else {
                    Cp::Other
                }
            }
            9 | 10 | 11 | 12 | 17 | 18 => {
                reader.bytes(4)?;
                Cp::Other
            }
            15 => {
                reader.bytes(3)?;
                Cp::Other
            }
            _ => return None,
        };
        pool.push(entry);
        index += 1;
    }

    reader.u16()?; // access
    reader.u16()?; // this
    reader.u16()?; // super
    let interfaces = reader.u16()? as usize;
    reader.bytes(interfaces * 2)?;
    let fields = reader.u16()? as usize;
    let mut values: HashMap<String, String> = HashMap::new();
    for _ in 0..fields {
        reader.u16()?; // access
        let name_index = reader.u16()?;
        let _descriptor = reader.u16()?;
        let attributes = reader.u16()? as usize;
        let name = cp_string(&pool, name_index).unwrap_or_default();
        for _ in 0..attributes {
            let attr_name = cp_string(&pool, reader.u16()?).unwrap_or_default();
            let len = reader.u32()? as usize;
            let bytes = reader.bytes(len)?;
            if attr_name == "ConstantValue" && bytes.len() == 2 {
                let constant_index = u16::from_be_bytes([bytes[0], bytes[1]]);
                if let Some(value) = cp_string(&pool, constant_index) {
                    values.insert(name.clone(), value);
                }
            }
        }
    }
    Some((
        values.get("MC_VERSION")?.clone(),
        values.get("OF_EDITION")?.clone(),
        values.get("OF_RELEASE")?.clone(),
    ))
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(len)?;
        if end > self.data.len() {
            return None;
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Some(slice)
    }

    fn u8(&mut self) -> Option<u8> {
        Some(*self.bytes(1)?.first()?)
    }

    fn u16(&mut self) -> Option<u16> {
        let bytes = self.bytes(2)?;
        Some(u16::from_be_bytes([bytes[0], bytes[1]]))
    }

    fn u32(&mut self) -> Option<u32> {
        let bytes = self.bytes(4)?;
        Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }
}

enum Cp {
    Utf8(String),
    String(u16),
    Other,
}

fn cp_string(pool: &[Cp], index: u16) -> Option<String> {
    match pool.get(index as usize)? {
        Cp::Utf8(value) => Some(value.clone()),
        Cp::String(utf8) => match pool.get(*utf8 as usize)? {
            Cp::Utf8(value) => Some(value.clone()),
            _ => None,
        },
        Cp::Other => None,
    }
}

/// Копирует installer в `<game>/.okruga/installers/optifine`, чтобы профиль
/// можно было переустановить без повторного выбора файла.
pub fn cache(game_dir: &Path, source: &Path) -> Result<Installer> {
    let inspected = inspect(source)?;
    let dir = cache_dir(game_dir);
    std::fs::create_dir_all(&dir)?;
    let filename = source
        .file_name()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| std::ffi::OsStr::new("OptiFine-installer.jar"));
    let destination = dir.join(filename);
    if source != destination {
        std::fs::copy(source, &destination).with_context(|| {
            format!(
                "не удалось скопировать OptiFine installer в {}",
                destination.display()
            )
        })?;
    }
    let mut installer = inspect(&destination)?;
    installer.minecraft = inspected.minecraft;
    installer.edition = inspected.edition;
    installer.release = inspected.release;
    installer.edition_release = inspected.edition_release;
    Ok(installer)
}

pub fn cache_dir(game_dir: &Path) -> PathBuf {
    game_dir.join(".okruga").join("installers").join("optifine")
}

/// Находит закэшированный installer по `edition_release`.
pub fn find_cached(game_dir: &Path, minecraft: &str, edition_release: &str) -> Result<Installer> {
    let dir = cache_dir(game_dir);
    let entries = std::fs::read_dir(&dir).with_context(|| {
        format!(
            "нет OptiFine installer в {}; выберите jar заново",
            dir.display()
        )
    })?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("jar") {
            continue;
        }
        if let Ok(installer) = inspect(&path) {
            if installer.minecraft == minecraft && installer.edition_release == edition_release {
                return Ok(installer);
            }
        }
    }
    bail!(
        "OptiFine {} не найден в {}; выберите installer заново",
        edition_release,
        dir.display()
    )
}

/// Все закэшированные installer'ы, по одному на `minecraft` + `edition_release`.
pub fn list_cached(game_dir: &Path) -> Vec<Installer> {
    let dir = cache_dir(game_dir);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    let mut result = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("jar") {
            continue;
        }
        if let Ok(installer) = inspect(&path) {
            if seen.insert((
                installer.minecraft.clone(),
                installer.edition_release.clone(),
            )) {
                result.push(installer);
            }
        }
    }
    result.sort_by(|left, right| {
        left.minecraft
            .cmp(&right.minecraft)
            .then(left.edition_release.cmp(&right.edition_release))
    });
    result
}

/// Проверяет, что OptiFine можно загрузить Forge-модом: для 1.17+ installer jar
/// содержит `META-INF/mods.toml` и `ITransformationService`.
pub fn validate_forge_mod(installer: &Installer) -> Result<()> {
    let file = std::fs::File::open(&installer.path)
        .with_context(|| format!("не удалось открыть {}", installer.path.display()))?;
    let mut archive = ZipArchive::new(file)
        .with_context(|| format!("не читается zip {}", installer.path.display()))?;
    if archive.by_name("META-INF/mods.toml").is_err() {
        bail!(
            "OptiFine {} не содержит META-INF/mods.toml; для Forge нужен OptiFine 1.17+",
            installer.edition_release
        );
    }
    Ok(())
}

/// Кладёт OptiFine jar в `mods` профиля Forge. Начиная с 1.17 OptiFine — обычный
/// Forge-мод, поэтому используется сам installer jar, без патча клиента.
pub fn install_forge_mod(
    instance: &crate::instance::Instance,
    game_dir: &Path,
    edition_release: &str,
) -> Result<PathBuf> {
    let installer = find_cached(game_dir, &instance.config.minecraft, edition_release)?;
    ensure_matches(&installer, &instance.config.minecraft)?;
    validate_forge_mod(&installer)?;
    let directory = instance.mods_dir();
    std::fs::create_dir_all(&directory)
        .with_context(|| format!("не удалось создать папку модов {}", directory.display()))?;
    let destination = directory.join(format!("OptiFine-{}.jar", installer.optifine_version()));
    let source_size = std::fs::metadata(&installer.path)
        .with_context(|| format!("не удалось прочитать {}", installer.path.display()))?
        .len();
    let current = std::fs::metadata(&destination)
        .map(|metadata| metadata.len())
        .ok();
    if current != Some(source_size) {
        std::fs::copy(&installer.path, &destination).with_context(|| {
            format!(
                "не удалось установить OptiFine как Forge-мод в {}",
                destination.display()
            )
        })?;
    }
    // При смене версии OptiFine убираем старый jar, иначе Forge увидит два мода.
    if let Ok(entries) = std::fs::read_dir(&directory) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path == destination {
                continue;
            }
            let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
                continue;
            };
            if name.starts_with("OptiFine-") && name.ends_with(".jar") {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    Ok(destination)
}

/// Готовит локальные библиотеки и version JSON. `patch` вызывается только если
/// патченного jar ещё нет; в тестах сюда передаётся детерминированная заглушка.
pub fn prepare(
    installer: &Installer,
    game_dir: &Path,
    vanilla_jar: &Path,
    patch: impl FnOnce(&Path, &Path, &Path) -> Result<()>,
) -> Result<Version> {
    if !vanilla_jar.is_file() {
        bail!("нет ванильного клиента {}", vanilla_jar.display());
    }
    let libraries = game_dir.join("libraries");
    let optifine_version = installer.optifine_version();
    let optifine_relative =
        format!("optifine/OptiFine/{optifine_version}/OptiFine-{optifine_version}.jar");
    let optifine_jar = libraries.join(&optifine_relative);
    if let Some(parent) = optifine_jar.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if !optifine_jar.is_file() || std::fs::metadata(&optifine_jar)?.len() == 0 {
        patch(&installer.path, vanilla_jar, &optifine_jar)?;
    }
    if !optifine_jar.is_file() {
        bail!("patcher OptiFine не создал {}", optifine_jar.display());
    }

    let mut libraries_json = Vec::new();
    if let Some(wrapper) = &installer.launchwrapper {
        let rel = format!("optifine/launchwrapper-of/{wrapper}/launchwrapper-of-{wrapper}.jar");
        let path = libraries.join(&rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        extract_entry(
            &installer.path,
            &format!("launchwrapper-of-{wrapper}.jar"),
            &path,
        )?;
        libraries_json.push(local_library(
            &format!("optifine:launchwrapper-of:{wrapper}"),
            &rel,
            &path,
        )?);
    } else {
        libraries_json.push(remote_library(
            "net.minecraft:launchwrapper:1.12",
            "net/minecraft/launchwrapper/1.12/launchwrapper-1.12.jar",
            LAUNCHWRAPPER_URL,
        ));
    }
    libraries_json.push(local_library(
        &format!("optifine:OptiFine:{optifine_version}"),
        &optifine_relative,
        &optifine_jar,
    )?);

    let version = Version {
        id: installer.id(),
        kind: "release".to_string(),
        main_class: "net.minecraft.launchwrapper.Launch".to_string(),
        assets: String::new(),
        asset_index: None,
        downloads: Default::default(),
        libraries: libraries_json,
        arguments: Arguments {
            game: vec![
                Argument::Plain("--tweakClass".to_string()),
                Argument::Plain("optifine.OptiFineTweaker".to_string()),
            ],
            jvm: Vec::new(),
        },
        legacy_arguments: None,
        java: None,
        logging: None,
        inherits_from: Some(installer.minecraft.clone()),
        minimum_launcher_version: Some(21),
        release_time: None,
    };
    crate::build::write_version_json(game_dir, &version, &version.id)?;
    Ok(version)
}

fn local_library(name: &str, relative: &str, path: &Path) -> Result<Library> {
    let size = std::fs::metadata(path)?.len();
    Ok(Library {
        name: name.to_string(),
        downloads: LibraryDownloads {
            artifact: Some(Download {
                path: Some(relative.to_string()),
                sha1: None,
                size: Some(size),
                // Пустой URL = локальный файл; libraries::download его не качает.
                url: String::new(),
            }),
            classifiers: HashMap::new(),
        },
        size: Some(size),
        ..Default::default()
    })
}

fn remote_library(name: &str, relative: &str, url: &str) -> Library {
    Library {
        name: name.to_string(),
        downloads: LibraryDownloads {
            artifact: Some(Download {
                path: Some(relative.to_string()),
                sha1: None,
                size: None,
                url: url.to_string(),
            }),
            classifiers: HashMap::new(),
        },
        ..Default::default()
    }
}

fn extract_entry(installer: &Path, name: &str, destination: &Path) -> Result<()> {
    let file = std::fs::File::open(installer)?;
    let mut archive = ZipArchive::new(file)?;
    let mut entry = archive
        .by_name(name)
        .with_context(|| format!("в installer нет {name}"))?;
    let mut output = std::fs::File::create(destination)
        .with_context(|| format!("не удалось создать {}", destination.display()))?;
    std::io::copy(&mut entry, &mut output)?;
    Ok(())
}

/// Проверяет/скачивает ванильный клиент, запускает OptiFine patcher и
/// возвращает child version JSON (с `inheritsFrom`).
pub async fn resolve(
    http: &crate::http::Http,
    meta: &Metadata,
    minecraft: &str,
    edition_release: &str,
    java: &Path,
    game_dir: &Path,
    progress: &Progress,
) -> Result<Version> {
    let installer = find_cached(game_dir, minecraft, edition_release)?;
    if installer.minecraft != minecraft {
        bail!(
            "OptiFine {} предназначен для Minecraft {}, а профиль — {}",
            edition_release,
            installer.minecraft,
            minecraft
        );
    }
    if progress.is_cancelled() {
        bail!("Операция отменена");
    }
    let vanilla = meta.resolve(minecraft).await?;
    let client = vanilla
        .downloads
        .client
        .as_ref()
        .context("в метаданных нет клиента Minecraft")?;
    let versions = game_dir.join("versions").join(minecraft);
    std::fs::create_dir_all(&versions)?;
    crate::build::write_version_json(game_dir, &vanilla, minecraft)?;
    let vanilla_jar = versions.join(format!("{minecraft}.jar"));
    let spec = FileSpec::new(client.url.clone())
        .size(client.size)
        .hash(Hash::maybe(
            crate::hashes::HashKind::Sha1,
            client.sha1.clone(),
        ));
    http.download(&spec, &vanilla_jar, progress).await?;
    if progress.is_cancelled() {
        bail!("Операция отменена");
    }

    let java = java.to_path_buf();
    let vanilla_copy = vanilla_jar.clone();
    let game = game_dir.to_path_buf();
    let version = crate::loader::blocking_with_cancel(
        progress,
        "OptiFine patcher прерван",
        move || {
            prepare(
                &installer,
                &game,
                &vanilla_copy,
                |installer, vanilla, output| run_patcher(&java, installer, vanilla, output),
            )
        },
    )
    .await?;
    meta.save_profile(&version)?;
    let version = meta.resolve(&version.id).await?;
    if progress.is_cancelled() {
        bail!("Операция отменена");
    }
    Ok(version)
}

fn run_patcher(java: &Path, installer: &Path, vanilla: &Path, output: &Path) -> Result<()> {
    let mut command = std::process::Command::new(java);
    command
        .arg("-cp")
        .arg(installer)
        .arg("optifine.Patcher")
        .arg(vanilla)
        .arg(installer)
        .arg(output)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let result = command.output().with_context(|| {
        format!(
            "не удалось запустить OptiFine patcher {}",
            installer.display()
        )
    })?;
    if !result.status.success() {
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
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
            "OptiFine patcher завершился с кодом {}:\n{tail}",
            result.status
        );
    }
    Ok(())
}

/// Проверяет, что выбранный jar похож на OptiFine installer.
pub fn validate_kind(path: &Path) -> Result<Installer> {
    inspect(path)
}

/// Проверяет, что installer подходит к заявленной версии MC.
pub fn ensure_matches(installer: &Installer, minecraft: &str) -> Result<()> {
    if installer.minecraft != minecraft {
        bail!(
            "OptiFine {} для Minecraft {}, а не {}",
            installer.edition_release,
            installer.minecraft,
            minecraft
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn push_u16(out: &mut Vec<u8>, value: u16) {
        out.extend_from_slice(&value.to_be_bytes());
    }

    fn push_u32(out: &mut Vec<u8>, value: u32) {
        out.extend_from_slice(&value.to_be_bytes());
    }

    fn fake_class() -> Vec<u8> {
        let mut out = Vec::new();
        push_u32(&mut out, 0xCAFE_BABE);
        push_u16(&mut out, 0);
        push_u16(&mut out, 65);
        push_u16(&mut out, 12);
        // 1 MC_VERSION
        out.push(1);
        push_u16(&mut out, 10);
        out.extend_from_slice(b"MC_VERSION");
        // 2 descriptor
        out.push(1);
        push_u16(&mut out, 18);
        out.extend_from_slice(b"Ljava/lang/String;");
        // 3 ConstantValue
        out.push(1);
        push_u16(&mut out, 13);
        out.extend_from_slice(b"ConstantValue");
        // 4 value 1.21.1
        out.push(1);
        push_u16(&mut out, 6);
        out.extend_from_slice(b"1.21.1");
        // 5 String -> 4
        out.push(8);
        push_u16(&mut out, 4);
        // 6 OF_EDITION
        out.push(1);
        push_u16(&mut out, 10);
        out.extend_from_slice(b"OF_EDITION");
        // 7 HD_U
        out.push(1);
        push_u16(&mut out, 4);
        out.extend_from_slice(b"HD_U");
        // 8 String -> 7
        out.push(8);
        push_u16(&mut out, 7);
        // 9 OF_RELEASE
        out.push(1);
        push_u16(&mut out, 10);
        out.extend_from_slice(b"OF_RELEASE");
        // 10 J1
        out.push(1);
        push_u16(&mut out, 2);
        out.extend_from_slice(b"J1");
        // 11 String -> 10
        out.push(8);
        push_u16(&mut out, 10);
        // class header
        push_u16(&mut out, 0x0021);
        push_u16(&mut out, 0);
        push_u16(&mut out, 0);
        push_u16(&mut out, 0); // interfaces
        push_u16(&mut out, 3); // fields
        for (name, value) in [(1u16, 5u16), (6, 8), (9, 11)] {
            push_u16(&mut out, 0x0019);
            push_u16(&mut out, name);
            push_u16(&mut out, 2);
            push_u16(&mut out, 1); // one attribute
            push_u16(&mut out, 3);
            push_u32(&mut out, 2);
            push_u16(&mut out, value);
        }
        push_u16(&mut out, 0); // methods
        push_u16(&mut out, 0); // class attributes
        out
    }

    fn fake_installer(dir: &Path, name: &str) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join(name);
        let file = std::fs::File::create(&path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("net/optifine/Config.class", options)
            .unwrap();
        zip.write_all(&fake_class()).unwrap();
        zip.start_file("launchwrapper-of.txt", options).unwrap();
        zip.write_all(b"9.9.9").unwrap();
        zip.start_file("launchwrapper-of-9.9.9.jar", options)
            .unwrap();
        zip.write_all(b"fake launchwrapper").unwrap();
        zip.start_file("META-INF/mods.toml", options).unwrap();
        zip.write_all(b"modLoader=\"javafml\"").unwrap();
        zip.finish().unwrap();
        path
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "okruga-optifine-{}-{}-{}",
            name,
            std::process::id(),
            crate::hashes::now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_config_class_and_filename() {
        let dir = temp_dir("inspect");
        let path = fake_installer(&dir, "OptiFine_1.21.1_HD_U_J1.jar");
        let installer = inspect(&path).unwrap();
        assert_eq!(installer.minecraft, "1.21.1");
        assert_eq!(installer.edition, "HD_U");
        assert_eq!(installer.release, "J1");
        assert_eq!(installer.edition_release, "HD_U_J1");
        assert_eq!(installer.launchwrapper.as_deref(), Some("9.9.9"));
        assert!(installer.id().contains("OptiFine_HD_U_J1"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prepare_extracts_libraries_and_builds_version() {
        let dir = temp_dir("prepare");
        let installer = inspect(&fake_installer(&dir, "OptiFine_1.21.1_HD_U_J1.jar")).unwrap();
        let game = dir.join("game");
        std::fs::create_dir_all(game.join("versions/1.21.1")).unwrap();
        let vanilla = game.join("versions/1.21.1/1.21.1.jar");
        std::fs::write(&vanilla, b"vanilla").unwrap();

        let version = prepare(&installer, &game, &vanilla, |_, _, output| {
            std::fs::write(output, b"patched").context("test patcher")
        })
        .unwrap();

        assert_eq!(version.id, "1.21.1-OptiFine_HD_U_J1");
        assert_eq!(version.inherits_from.as_deref(), Some("1.21.1"));
        assert_eq!(version.main_class, "net.minecraft.launchwrapper.Launch");
        assert!(version
            .libraries
            .iter()
            .any(|library| { library.name.contains("launchwrapper-of:9.9.9") }));
        assert!(version
            .libraries
            .iter()
            .any(|library| library.name.contains("optifine:OptiFine")));
        let patched =
            game.join("libraries/optifine/OptiFine/1.21.1_HD_U_J1/OptiFine-1.21.1_HD_U_J1.jar");
        assert_eq!(std::fs::read(&patched).unwrap(), b"patched");
        let wrapper =
            game.join("libraries/optifine/launchwrapper-of/9.9.9/launchwrapper-of-9.9.9.jar");
        assert_eq!(std::fs::read(&wrapper).unwrap(), b"fake launchwrapper");
        let json = game.join("versions/1.21.1-OptiFine_HD_U_J1/1.21.1-OptiFine_HD_U_J1.json");
        let stored: Version = serde_json::from_slice(&std::fs::read(json).unwrap()).unwrap();
        assert_eq!(stored.id, version.id);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn caches_and_finds_installer() {
        let dir = temp_dir("cache");
        let source = fake_installer(&dir.join("source"), "OptiFine_1.21.1_HD_U_J1.jar");
        let game = dir.join("game");
        std::fs::create_dir_all(&game).unwrap();
        let cached = cache(&game, &source).unwrap();
        assert!(cached.path.is_file());
        let found = find_cached(&game, "1.21.1", "HD_U_J1").unwrap();
        assert_eq!(found.path, cached.path);
        assert!(find_cached(&game, "1.21", "HD_U_J1").is_err());
        assert!(find_cached(&game, "1.21.1", "HD_U_X9").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lists_cached_installers() {
        let dir = temp_dir("list-cache");
        let game = dir.join("game");
        std::fs::create_dir_all(&game).unwrap();
        cache(
            &game,
            &fake_installer(&dir.join("one"), "OptiFine_1.21.1_HD_U_J1.jar"),
        )
        .unwrap();
        let legacy = dir.join("two").join("OptiFine_1.20.1_HD_U_I6.jar");
        std::fs::create_dir_all(legacy.parent().unwrap()).unwrap();
        let file = std::fs::File::create(&legacy).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        zip.start_file("readme.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"no config").unwrap();
        zip.finish().unwrap();
        cache(&game, &legacy).unwrap();
        let cached = list_cached(&game);
        assert_eq!(cached.len(), 2);
        assert_eq!(cached[0].minecraft, "1.20.1");
        assert_eq!(cached[1].minecraft, "1.21.1");
        assert!(list_cached(&dir.join("missing")).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn installs_optifine_as_forge_mod() {
        let dir = temp_dir("forge-mod");
        let game = dir.join("game");
        let source = fake_installer(&dir.join("source"), "OptiFine_1.21.1_HD_U_J1.jar");
        let cached = cache(&game, &source).unwrap();
        let instance = crate::instance::Instance::create(
            dir.join("instance"),
            crate::instance::InstanceConfig {
                minecraft: "1.21.1".to_string(),
                loader: Some(crate::manifest::PackLoader {
                    kind: crate::manifest::LoaderKind::Forge,
                    version: "52.0.1".to_string(),
                }),
                ..Default::default()
            },
        )
        .unwrap();
        let jar = install_forge_mod(&instance, &game, "HD_U_J1").unwrap();
        assert_eq!(
            jar.file_name().and_then(|name| name.to_str()),
            Some("OptiFine-1.21.1_HD_U_J1.jar")
        );
        assert_eq!(
            std::fs::read(&jar).unwrap(),
            std::fs::read(&cached.path).unwrap()
        );

        let stale = instance.mods_dir().join("OptiFine-1.20.1_HD_U_I6.jar");
        std::fs::write(&stale, b"old").unwrap();
        install_forge_mod(&instance, &game, "HD_U_J1").unwrap();
        assert!(!stale.exists());
        assert!(jar.is_file());

        let mut other = instance.clone();
        other.config.minecraft = "1.20.1".to_string();
        assert!(install_forge_mod(&other, &game, "HD_U_J1").is_err());
        assert!(install_forge_mod(&instance, &game, "HD_U_X9").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_forge_mod_without_mods_toml() {
        let dir = temp_dir("forge-legacy");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("OptiFine_1.12.2_HD_U_G5.jar");
        let file = std::fs::File::create(&path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        zip.start_file(
            "optifine/Config.class",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(&fake_class()).unwrap();
        zip.finish().unwrap();
        let installer = inspect(&path).unwrap();
        assert!(validate_forge_mod(&installer).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn falls_back_to_filename_without_config_class() {
        let dir = temp_dir("filename");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("OptiFine_1.20.1_HD_U_I6.jar");
        let file = std::fs::File::create(&path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        zip.start_file("readme.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"no config").unwrap();
        zip.finish().unwrap();
        let installer = inspect(&path).unwrap();
        assert_eq!(installer.minecraft, "1.20.1");
        assert_eq!(installer.edition_release, "HD_U_I6");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_random_jar() {
        let dir = temp_dir("bad");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("random.jar");
        std::fs::write(&path, b"not a zip").unwrap();
        assert!(inspect(&path).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
