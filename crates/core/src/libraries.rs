//! Библиотеки Minecraft: фильтрация по правилам, maven-пути, classpath,
//! распаковка нативных библиотек.

use crate::hashes::maven_path;
use crate::http::{FileSpec, Hash, Http};
use crate::meta::model::{Download, Library, Version};
use crate::meta::{allowed, Env};
use crate::progress::Progress;
use anyhow::{Context, Result};
use std::collections::HashSet;
use std::fs::File;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct LibraryFile {
    pub name: String,
    pub path: PathBuf,
    pub url: String,
    pub sha1: Option<String>,
    pub size: Option<u64>,
    pub classpath: bool,
    pub native: bool,
    pub exclude: Vec<String>,
}

impl LibraryFile {
    pub fn spec(&self) -> FileSpec {
        FileSpec::new(self.url.clone())
            .size(self.size)
            .hash(Hash::maybe(
                crate::hashes::HashKind::Sha1,
                self.sha1.clone(),
            ))
    }
}

/// Список файлов библиотек для текущей платформы. Нативные архивы помечены
/// `native` и не попадают в classpath.
pub fn resolve(version: &Version, env: &Env, libraries_dir: &Path) -> Vec<LibraryFile> {
    let mut files = Vec::new();
    let mut seen = HashSet::new();

    for library in &version.libraries {
        if !allowed(library.rules.as_ref(), env) {
            continue;
        }
        for file in library_files(library, env, libraries_dir) {
            let key = file.path.to_string_lossy().to_lowercase();
            if seen.insert(key) {
                files.push(file);
            }
        }
    }
    files
}

fn library_files(library: &Library, env: &Env, libraries_dir: &Path) -> Vec<LibraryFile> {
    let mut result = Vec::new();
    let exclude = library
        .extract
        .as_ref()
        .map(|extract| extract.exclude.clone())
        .unwrap_or_default();

    // Современный формат: artifact может быть нативным архивом с классификатором
    // `natives-windows` и т.п.
    if let Some(artifact) = &library.downloads.artifact {
        let path_text = artifact
            .path
            .clone()
            .or_else(|| maven_path(&library.name))
            .unwrap_or_default();
        let native = is_native(&library.name, &path_text);
        if !path_text.is_empty() {
            result.push(make_file(
                &library.name,
                libraries_dir,
                &path_text,
                artifact,
                !native,
                native,
                exclude.clone(),
            ));
        }
    }

    // Старый формат: artifact в classpath, отдельный classifier для нативов.
    if let Some(template) = library.natives.get(&env.os) {
        let classifier = template.replace("${arch}", if env.arch == "x86" { "32" } else { "64" });
        if let Some(download) = library.downloads.classifiers.get(&classifier) {
            let coordinate = classifier_coordinate(&library.name, &classifier);
            let path_text = download
                .path
                .clone()
                .or_else(|| maven_path(&coordinate))
                .unwrap_or_default();
            if !path_text.is_empty() {
                result.push(make_file(
                    &library.name,
                    libraries_dir,
                    &path_text,
                    download,
                    false,
                    true,
                    exclude.clone(),
                ));
            }
        }
    }

    // Профили загрузчиков (Fabric/Quilt): только maven-координата и база URL.
    if result.is_empty() {
        if let Some(base) = library.url.as_deref() {
            if let Some(path) = maven_path(&library.name) {
                let native = is_native(&library.name, &path);
                let download = Download {
                    path: Some(path.clone()),
                    sha1: library.sha1.clone(),
                    size: library.size,
                    url: join_url(base, &path),
                };
                result.push(make_file(
                    &library.name,
                    libraries_dir,
                    &path,
                    &download,
                    !native,
                    native,
                    exclude,
                ));
            }
        }
    }

    result
}

fn make_file(
    name: &str,
    libraries_dir: &Path,
    relative: &str,
    download: &Download,
    classpath: bool,
    native: bool,
    exclude: Vec<String>,
) -> LibraryFile {
    LibraryFile {
        name: name.to_string(),
        path: libraries_dir.join(relative),
        url: download.url.clone(),
        sha1: download.sha1.clone(),
        size: download.size,
        classpath,
        native,
        exclude,
    }
}

fn is_native(name: &str, artifact_path: &str) -> bool {
    let classifier = name.split(':').nth(3).unwrap_or("");
    classifier.starts_with("natives-") || artifact_path.contains("-natives-")
}

fn classifier_coordinate(name: &str, classifier: &str) -> String {
    let mut parts: Vec<&str> = name.split(':').collect();
    if parts.len() >= 4 {
        parts[3] = classifier;
        parts[..4].join(":")
    } else {
        format!("{name}:{classifier}")
    }
}

fn join_url(base: &str, path: &str) -> String {
    if base.ends_with('/') {
        format!("{base}{path}")
    } else {
        format!("{base}/{path}")
    }
}

/// Скачивает все библиотеки и клиентский jar.
pub async fn download(http: &Http, files: &[LibraryFile], progress: &Progress) -> Result<()> {
    let total: u64 = files.iter().filter_map(|file| file.size).sum();
    progress.set_total(total);
    let items = files
        .iter()
        .map(|file| (file.spec(), file.path.clone()))
        .collect();
    http.download_many(items, 12, progress).await
}

pub fn classpath(files: &[LibraryFile], client_jar: &Path) -> String {
    let separator = if cfg!(windows) { ';' } else { ':' };
    let mut paths: Vec<String> = files
        .iter()
        .filter(|file| file.classpath)
        .map(|file| file.path.to_string_lossy().to_string())
        .collect();
    paths.push(client_jar.to_string_lossy().to_string());
    paths.join(&separator.to_string())
}

/// Распаковывает нативные библиотеки во временную папку инстанса.
pub fn extract_natives(files: &[LibraryFile], natives_dir: &Path) -> Result<usize> {
    if natives_dir.exists() {
        std::fs::remove_dir_all(natives_dir)
            .with_context(|| format!("не удалось очистить {}", natives_dir.display()))?;
    }
    std::fs::create_dir_all(natives_dir)?;
    let mut extracted = 0;

    for file in files.iter().filter(|file| file.native) {
        let archive_file = File::open(&file.path)
            .with_context(|| format!("нет файла библиотеки {}", file.path.display()))?;
        let mut archive = zip::ZipArchive::new(archive_file)
            .with_context(|| format!("повреждён архив {}", file.path.display()))?;
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index)?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().to_string();
            if name.starts_with("META-INF/")
                || file.exclude.iter().any(|prefix| name.starts_with(prefix))
            {
                continue;
            }
            let relative = entry.mangled_name();
            let destination = natives_dir.join(relative);
            if let Some(parent) = destination.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut output = File::create(&destination)
                .with_context(|| format!("не удалось создать {}", destination.display()))?;
            std::io::copy(&mut entry, &mut output)?;
            extracted += 1;
        }
    }
    Ok(extracted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_detection() {
        assert!(is_native(
            "org.lwjgl:lwjgl:3.4.3:natives-windows",
            "org/lwjgl/lwjgl/3.4.3/lwjgl-3.4.3-natives-windows.jar"
        ));
        assert!(!is_native(
            "org.lwjgl:lwjgl:3.4.3",
            "org/lwjgl/lwjgl/3.4.3/lwjgl-3.4.3.jar"
        ));
    }

    #[test]
    fn urls_are_joined() {
        assert_eq!(
            join_url("https://maven.fabricmc.net/", "a/b.jar"),
            "https://maven.fabricmc.net/a/b.jar"
        );
        assert_eq!(
            join_url("https://maven.fabricmc.net", "a/b.jar"),
            "https://maven.fabricmc.net/a/b.jar"
        );
    }
}
