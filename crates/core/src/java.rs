//! Поиск установленной Java и авто-установка рантайма Mojang.

use crate::hashes::{sha1_hex, HashKind};
use crate::http::{FileSpec, Hash, Http};
use crate::meta::model::Version;
use crate::meta::Env;
use crate::progress::Progress;
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const RUNTIME_MANIFEST_URL: &str =
    "https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug)]
pub struct JavaInstall {
    pub exe: PathBuf,
    pub version: String,
    pub major: u32,
}

impl JavaInstall {
    pub fn display_path(&self) -> String {
        let text = self.exe.display().to_string();
        text.strip_prefix(r"\\?\").unwrap_or(&text).to_string()
    }

    pub fn description(&self) -> String {
        format!("Java {} ({})", self.version, self.display_path())
    }
}

/// Опрашивает `java -XshowSettings:properties -version` и достаёт версию.
pub fn probe(exe: &Path) -> Option<JavaInstall> {
    let mut command = Command::new(exe);
    command
        .args(["-XshowSettings:properties", "-version"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command.output().ok()?;
    let mut text = String::from_utf8_lossy(&output.stderr).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stdout));

    let version = text
        .lines()
        .find_map(|line| {
            line.trim()
                .strip_prefix("java.version = ")
                .map(|value| value.trim().to_string())
        })
        .or_else(|| quoted_version(&text))?;
    let major = major_of(&version);
    if major == 0 {
        return None;
    }
    Some(JavaInstall {
        exe: exe.to_path_buf(),
        version,
        major,
    })
}

fn quoted_version(text: &str) -> Option<String> {
    let start = text.find(" version \"")? + " version \"".len();
    let rest = &text[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn major_of(version: &str) -> u32 {
    let value = version.strip_prefix("1.").unwrap_or(version);
    value
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .unwrap_or("")
        .parse()
        .unwrap_or(0)
}

/// Все найденные Java: настроенная вручную, JAVA_HOME, PATH, стандартные
/// каталоги установок и рантаймы лаунчера.
pub fn discover(configured: Option<&Path>, java_root: &Path) -> Vec<JavaInstall> {
    let mut candidates = Vec::new();
    if let Some(path) = configured {
        push_candidate(&mut candidates, path);
    }
    if let Some(java_home) = std::env::var_os("JAVA_HOME") {
        push_candidate(&mut candidates, Path::new(&java_home));
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let exe = dir.join("java.exe");
            if exe.is_file() {
                candidates.push(exe);
            }
        }
    }
    for root in standard_roots() {
        scan_children(&mut candidates, &root);
    }
    scan_children(&mut candidates, java_root);

    let mut seen = HashSet::new();
    let mut installs = Vec::new();
    for candidate in candidates {
        let Ok(canonical) = candidate.canonicalize() else {
            continue;
        };
        if !seen.insert(canonical.to_string_lossy().to_lowercase()) {
            continue;
        }
        if let Some(install) = probe(&canonical) {
            installs.push(install);
        }
        if installs.len() >= 24 {
            break;
        }
    }
    installs.sort_by_key(|right| std::cmp::Reverse(right.major));
    installs
}

type JavaCache = HashMap<String, (Instant, Vec<JavaInstall>)>;

fn java_cache() -> &'static Mutex<JavaCache> {
    static CACHE: OnceLock<Mutex<JavaCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cache_key(configured: Option<&Path>, java_root: &Path) -> String {
    format!(
        "{}|{}",
        configured
            .map(|path| path.display().to_string())
            .unwrap_or_default(),
        java_root.display()
    )
}

/// Кэширует поиск Java на 5 минут: `install_base` не должен запускать probe
/// всех JDK при каждом запуске игры.
fn discover_cached(configured: Option<&Path>, java_root: &Path) -> Vec<JavaInstall> {
    let key = cache_key(configured, java_root);
    if let Ok(cache) = java_cache().lock() {
        if let Some((at, installs)) = cache.get(&key) {
            if at.elapsed() < Duration::from_secs(300) {
                return installs.clone();
            }
        }
    }
    let installs = discover(configured, java_root);
    if let Ok(mut cache) = java_cache().lock() {
        cache.insert(key, (Instant::now(), installs.clone()));
    }
    installs
}

fn invalidate_cache() {
    if let Ok(mut cache) = java_cache().lock() {
        cache.clear();
    }
}

fn push_candidate(candidates: &mut Vec<PathBuf>, path: &Path) {
    if path.is_file() {
        candidates.push(path.to_path_buf());
        return;
    }
    if !path.is_dir() {
        return;
    }
    let bin = path.join("bin");
    for name in ["java.exe", "javaw.exe"] {
        let exe = bin.join(name);
        if exe.is_file() {
            candidates.push(exe);
        }
    }
    let direct = path.join("java.exe");
    if direct.is_file() {
        candidates.push(direct);
    }
}

fn scan_children(candidates: &mut Vec<PathBuf>, root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            push_candidate(candidates, &path);
        }
    }
}

fn standard_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if cfg!(windows) {
        if let Some(program_files) = std::env::var_os("ProgramFiles") {
            let base = PathBuf::from(program_files);
            for name in [
                "Java",
                "Eclipse Adoptium",
                "Microsoft",
                "Zulu",
                "BellSoft",
                "Amazon Corretto",
                "AdoptOpenJDK",
            ] {
                roots.push(base.join(name));
            }
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            roots.push(PathBuf::from(local).join("Programs/Eclipse Adoptium"));
        }
    } else {
        roots.push(PathBuf::from("/usr/lib/jvm"));
        roots.push(PathBuf::from("/Library/Java/JavaVirtualMachines"));
    }
    roots
}

/// Возвращает подходящую Java: сначала локальную, затем скачивает рантайм
/// Mojang, указанный в метаданных версии.
pub async fn ensure(
    http: &Http,
    version: &Version,
    configured: Option<&Path>,
    java_root: &Path,
    cache_dir: &Path,
    progress: &Progress,
) -> Result<JavaInstall> {
    let required = version.java_major().unwrap_or(8);
    let mut installs = discover_cached(configured, java_root);
    installs.sort_by_key(|left| left.major);
    if let Some(install) = installs
        .iter()
        .find(|install| install.major == required && install.exe.is_file())
    {
        return Ok(install.clone());
    }

    let component = version
        .java
        .as_ref()
        .and_then(|java| java.component.clone())
        .with_context(|| {
            format!("для Minecraft нужна Java {required}, но в метаданных нет компонента рантайма")
        })?;
    if !safe_component(&component) {
        bail!("некорректное имя компонента Java: {component}");
    }

    progress.set_label(format!("Java {required}: скачивание рантайма"));
    let install = provision(http, &component, java_root, cache_dir, progress).await?;
    invalidate_cache();
    if install.major < required {
        bail!(
            "установленный рантайм {} старее требуемой Java {required}",
            install.version
        );
    }
    Ok(install)
}

/// Скачивает рантайм Mojang по компоненту (`java-runtime-epsilon` и т.п.).
pub async fn provision(
    http: &Http,
    component: &str,
    java_root: &Path,
    cache_dir: &Path,
    progress: &Progress,
) -> Result<JavaInstall> {
    std::fs::create_dir_all(cache_dir)?;
    let cache_file = cache_dir.join("java-runtime-all.json");
    let bytes = match http.get_bytes(RUNTIME_MANIFEST_URL).await {
        Ok(bytes) => {
            let _ = std::fs::write(&cache_file, &bytes);
            bytes
        }
        Err(error) => std::fs::read(&cache_file)
            .with_context(|| format!("не удалось получить список рантаймов Java: {error}"))?,
    };
    let all: Value = serde_json::from_slice(&bytes).context("некорректный all.json Java")?;
    let platform = Env::current().runtime_platform();
    let entry = all
        .get(platform)
        .and_then(|value| value.get(component))
        .and_then(Value::as_array)
        .and_then(|entries| entries.first())
        .with_context(|| format!("нет рантайма {component} для {platform}"))?;
    let manifest = entry
        .get("manifest")
        .context("в описании рантайма нет manifest")?;
    let manifest_url = manifest
        .get("url")
        .and_then(Value::as_str)
        .context("в manifest нет url")?;
    let manifest_sha1 = manifest.get("sha1").and_then(Value::as_str);

    let manifest_bytes = http.get_bytes(manifest_url).await?;
    if let Some(expected) = manifest_sha1 {
        if !sha1_hex(&manifest_bytes).eq_ignore_ascii_case(expected) {
            bail!("SHA-1 манифеста рантайма не совпал");
        }
    }
    let manifest: Value =
        serde_json::from_slice(&manifest_bytes).context("некорректный манифест рантайма")?;
    let files = manifest
        .get("files")
        .and_then(Value::as_object)
        .context("в манифесте рантайма нет files")?;

    let target = java_root.join(component);
    let mut items = Vec::new();
    let mut total = 0u64;
    for (relative, info) in files {
        if info.get("type").and_then(Value::as_str) != Some("file") {
            continue;
        }
        let Some(raw) = info.pointer("/downloads/raw") else {
            continue;
        };
        let Some(url) = raw.get("url").and_then(Value::as_str) else {
            continue;
        };
        let size = raw.get("size").and_then(Value::as_u64);
        let sha1 = raw.get("sha1").and_then(Value::as_str).map(str::to_string);
        if !safe_relative(relative) {
            bail!("некорректный путь файла рантайма: {relative}");
        }
        let destination = target.join(Path::new(relative));
        total += size.unwrap_or(0);
        let spec = FileSpec::new(url)
            .size(size)
            .hash(Hash::maybe(HashKind::Sha1, sha1));
        items.push((spec, destination));
    }
    if items.is_empty() {
        bail!("рантайм {component} не содержит файлов для скачивания");
    }

    let exe = target.join("bin").join("java.exe");
    if exe.is_file() {
        if let Some(install) = probe(&exe) {
            return Ok(install);
        }
    }

    progress.set_total(total);
    http.download_many(items, 8, progress).await?;

    let marker = serde_json::json!({
        "component": component,
        "installed": crate::hashes::now_secs(),
    });
    let _ = std::fs::write(
        target.join(".okruga-runtime.json"),
        serde_json::to_vec_pretty(&marker)?,
    );

    let exe = ["java.exe", "javaw.exe"]
        .iter()
        .map(|name| target.join("bin").join(name))
        .find(|path| path.is_file())
        .with_context(|| format!("в рантайме {component} нет bin/java.exe"))?;
    let install = probe(&exe).with_context(|| format!("не удалось запустить {}", exe.display()))?;
    invalidate_cache();
    Ok(install)
}

fn safe_component(value: &str) -> bool {
    !value.is_empty()
        && value != "."
        && value != ".."
        && !value.contains("..")
        && value.len() <= 64
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Относительный путь файла рантайма не должен выходить за папку Java.
fn safe_relative(relative: &str) -> bool {
    let path = Path::new(relative);
    !relative.is_empty()
        && !path.is_absolute()
        && !path.components().any(|component| {
            matches!(
                component,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        })
}

/// Небольшая пауза, чтобы не дёргать антивирус при массовом запуске Java.
pub async fn settle() {
    tokio::time::sleep(Duration::from_millis(50)).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_versions() {
        assert_eq!(major_of("25.0.5"), 25);
        assert_eq!(major_of("1.8.0_412"), 8);
        assert_eq!(major_of("17"), 17);
    }

    #[test]
    fn quoted_fallback() {
        let text = "openjdk version \"21.0.1\" 2023-10-17";
        assert_eq!(quoted_version(text).as_deref(), Some("21.0.1"));
    }

    #[test]
    fn rejects_unsafe_runtime_paths() {
        assert!(safe_component("java-runtime-epsilon"));
        assert!(!safe_component(".."));
        assert!(!safe_component("."));
        assert!(!safe_component("bad/component"));
        assert!(safe_relative("bin/java.exe"));
        assert!(safe_relative("lib/modules"));
        assert!(!safe_relative("../escape.exe"));
        assert!(!safe_relative("bin/../../escape.exe"));
        assert!(!safe_relative("/abs/java.exe"));
        #[cfg(windows)]
        assert!(!safe_relative("C:/escape.exe"));
    }
}
