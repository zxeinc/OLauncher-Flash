//! HTTP-слой: ретраи, параллельные загрузки, проверка размера и хэша,
//! атомарная запись через временный файл.

use crate::hashes::{hash_file, HashKind};
use crate::progress::Progress;
use anyhow::{bail, Context, Result};
use futures_util::StreamExt;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;

/// Таймаут небольших GET (метаданные, JSON, манифесты). Большие файлы идут
/// через `download` и используют общий таймаут клиента.
const METADATA_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Clone, Debug)]
pub struct Hash {
    pub kind: HashKind,
    pub value: String,
}

impl Hash {
    pub fn new(kind: HashKind, value: impl Into<String>) -> Self {
        Self {
            kind,
            value: value.into(),
        }
    }

    pub fn maybe(kind: HashKind, value: Option<String>) -> Option<Self> {
        value
            .filter(|text| text.len() == kind.hex_len())
            .map(|text| Self::new(kind, text))
    }
}

#[derive(Clone, Debug)]
pub struct FileSpec {
    pub url: String,
    pub size: Option<u64>,
    pub hash: Option<Hash>,
}

impl FileSpec {
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            size: None,
            hash: None,
        }
    }

    pub fn size(mut self, size: Option<u64>) -> Self {
        self.size = size;
        self
    }

    pub fn hash(mut self, hash: Option<Hash>) -> Self {
        self.hash = hash;
        self
    }
}

#[derive(Clone)]
pub struct Http {
    client: reqwest::Client,
    verified: Arc<Mutex<VerifyState>>,
}

#[derive(Clone, Serialize, Deserialize)]
struct VerifyEntry {
    size: u64,
    modified: u64,
    hash: String,
}

#[derive(Default, Serialize, Deserialize)]
struct VerifyCacheFile {
    entries: HashMap<String, VerifyEntry>,
}

#[derive(Serialize, Deserialize)]
struct CachedResponse {
    etag: String,
    body: String,
}

#[derive(Serialize)]
struct VerifyCacheRef<'a> {
    entries: &'a HashMap<String, VerifyEntry>,
}

#[derive(Default)]
struct VerifyState {
    path: Option<PathBuf>,
    entries: HashMap<String, VerifyEntry>,
    dirty: usize,
    last_save: Option<Instant>,
}

impl Http {
    pub fn new() -> Result<Self> {
        let client = reqwest::Client::builder()
            .user_agent(concat!(
                "OkrugaLauncher/",
                env!("CARGO_PKG_VERSION"),
                " (Minecraft launcher)"
            ))
            .connect_timeout(Duration::from_secs(20))
            .timeout(Duration::from_secs(1800))
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()
            .context("не удалось создать HTTP-клиент")?;
        Ok(Self {
            client,
            verified: Arc::new(Mutex::new(VerifyState::default())),
        })
    }

    /// Включает дисковый кэш проверенных файлов, чтобы не хэшировать
    /// библиотеки и ассеты при каждом запуске.
    pub fn use_verify_cache(&self, path: impl Into<PathBuf>) {
        let path = path.into();
        let loaded = crate::files::read_json::<VerifyCacheFile>(&path).unwrap_or_default();
        if let Ok(mut state) = self.verified.lock() {
            state.path = Some(path);
            state.entries = loaded.entries;
            state.dirty = 0;
            state.last_save = None;
        }
    }

    /// Сбрасывает кэш проверенных файлов на диск, если были изменения.
    pub fn flush_verify_cache(&self) {
        let prepared = {
            let mut state = match self.verified.lock() {
                Ok(state) => state,
                Err(_) => return,
            };
            if state.dirty == 0 {
                return;
            }
            let Some(path) = state.path.clone() else {
                state.dirty = 0;
                return;
            };
            let bytes = match serde_json::to_vec(&VerifyCacheRef {
                entries: &state.entries,
            }) {
                Ok(bytes) => bytes,
                Err(_) => return,
            };
            state.dirty = 0;
            state.last_save = Some(Instant::now());
            (path, bytes)
        };
        let (path, bytes) = prepared;
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, bytes).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }

    fn remember_verified(&self, key: String, size: u64, modified: u64, hash: String) {
        let mut flush = false;
        if let Ok(mut state) = self.verified.lock() {
            state.entries.insert(
                key,
                VerifyEntry {
                    size,
                    modified,
                    hash,
                },
            );
            state.dirty += 1;
            flush = state.dirty >= 64
                || state
                    .last_save
                    .map(|saved| saved.elapsed() > Duration::from_secs(5))
                    .unwrap_or(false);
        }
        if flush {
            self.flush_verify_cache();
        }
    }

    /// Проверяет уже лежащий файл по хэшу. Кэш учитывает размер и mtime,
    /// поэтому повторные запуски не пересчитывают хэши всех ассетов.
    fn verify_existing(&self, path: &Path, hash: &Hash, size: u64, modified: u64) -> bool {
        let key = path.to_string_lossy().to_string();
        if let Ok(state) = self.verified.lock() {
            if let Some(entry) = state.entries.get(&key) {
                if entry.size == size
                    && entry.modified == modified
                    && entry.hash.eq_ignore_ascii_case(&hash.value)
                {
                    return true;
                }
            }
        }
        let actual = match hash_file(path, hash.kind) {
            Ok(actual) => actual,
            Err(_) => return false,
        };
        let matches = actual.eq_ignore_ascii_case(&hash.value);
        if matches {
            self.remember_verified(key, size, modified, hash.value.clone());
        }
        matches
    }

    pub async fn get_bytes(&self, url: &str) -> Result<Vec<u8>> {
        let mut last_error = None;
        for attempt in 0..3u32 {
            match self.client.get(url).timeout(METADATA_TIMEOUT).send().await {
                Ok(response) => {
                    let status = response.status();
                    if status.is_success() {
                        return Ok(response.bytes().await?.to_vec());
                    }
                    last_error = Some(anyhow::anyhow!("HTTP {status} для {url}"));
                    if status.is_client_error() && status != reqwest::StatusCode::TOO_MANY_REQUESTS
                    {
                        break;
                    }
                }
                Err(error) => last_error = Some(error.into()),
            }
            tokio::time::sleep(Duration::from_millis(400 * (u64::from(attempt) + 1))).await;
        }
        Err(last_error.unwrap_or_else(|| anyhow::anyhow!("не удалось скачать {url}")))
    }

    /// GET с жёстким лимитом размера: для недоверенных JSON, `.mrpack` и
    /// других ответов, которые нельзя тянуть в память целиком.
    pub async fn get_bytes_limited(&self, url: &str, max: u64) -> Result<Vec<u8>> {
        let mut last_error = None;
        for attempt in 0..3u32 {
            match self.client.get(url).timeout(METADATA_TIMEOUT).send().await {
                Ok(mut response) => {
                    let status = response.status();
                    if status.is_success() {
                        if response.content_length().map(|len| len > max) == Some(true) {
                            bail!("ответ {url} больше {} МБ", max / 1_048_576);
                        }
                        let mut bytes = Vec::new();
                        loop {
                            match response.chunk().await {
                                Ok(Some(chunk)) => {
                                    if bytes.len() as u64 + chunk.len() as u64 > max {
                                        bail!("ответ {url} больше {} МБ", max / 1_048_576);
                                    }
                                    bytes.extend_from_slice(&chunk);
                                }
                                Ok(None) => return Ok(bytes),
                                Err(error) => {
                                    last_error = Some(error.into());
                                    break;
                                }
                            }
                        }
                    } else {
                        last_error = Some(anyhow::anyhow!("HTTP {status} для {url}"));
                        if status.is_client_error()
                            && status != reqwest::StatusCode::TOO_MANY_REQUESTS
                        {
                            break;
                        }
                    }
                }
                Err(error) => last_error = Some(error.into()),
            }
            tokio::time::sleep(Duration::from_millis(400 * (u64::from(attempt) + 1))).await;
        }
        Err(last_error.unwrap_or_else(|| anyhow::anyhow!("не удалось скачать {url}")))
    }

    pub async fn get_json<T: DeserializeOwned>(&self, url: &str) -> Result<T> {
        let bytes = self.get_bytes(url).await?;
        serde_json::from_slice(&bytes).with_context(|| format!("некорректный JSON: {url}"))
    }

    /// GET JSON с условным запросом по ETag. Повторный ответ 304 не тратит
    /// лимит GitHub API и не перекачивает дерево; при 403/429/5xx/сетевой
    /// ошибке возвращается последний удачный ответ из кэша.
    pub async fn get_json_cached<T: DeserializeOwned>(
        &self,
        url: &str,
        cache_path: &Path,
    ) -> Result<T> {
        let cached = crate::files::read_json::<CachedResponse>(cache_path)
            .filter(|entry| !entry.body.is_empty());
        let mut last_error: Option<anyhow::Error> = None;
        for attempt in 0..3u32 {
            let mut request = self.client.get(url).timeout(METADATA_TIMEOUT);
            if let Some(entry) = &cached {
                if !entry.etag.is_empty() {
                    request = request.header(reqwest::header::IF_NONE_MATCH, &entry.etag);
                }
            }
            match request.send().await {
                Ok(response) => {
                    let status = response.status();
                    if status == reqwest::StatusCode::NOT_MODIFIED {
                        if let Some(entry) = &cached {
                            return serde_json::from_str(&entry.body)
                                .with_context(|| format!("некорректный кэш JSON: {url}"));
                        }
                    }
                    if status.is_success() {
                        let etag = response
                            .headers()
                            .get(reqwest::header::ETAG)
                            .and_then(|value| value.to_str().ok())
                            .unwrap_or("")
                            .to_string();
                        let bytes = response.bytes().await?;
                        let value: T = serde_json::from_slice(&bytes)
                            .with_context(|| format!("некорректный JSON: {url}"))?;
                        if !etag.is_empty() {
                            if let Ok(body) = String::from_utf8(bytes.to_vec()) {
                                let entry = CachedResponse { etag, body };
                                if let Ok(data) = serde_json::to_vec(&entry) {
                                    if let Some(parent) = cache_path.parent() {
                                        let _ = std::fs::create_dir_all(parent);
                                    }
                                    let tmp = cache_path.with_extension("json.tmp");
                                    if std::fs::write(&tmp, data).is_ok() {
                                        let _ = std::fs::rename(&tmp, cache_path);
                                    }
                                }
                            }
                        }
                        return Ok(value);
                    }
                    if response
                        .headers()
                        .get("x-ratelimit-remaining")
                        .is_some_and(|v| v == "0")
                        && matches!(status.as_u16(), 403 | 429)
                    {
                        last_error=Some(anyhow::anyhow!("Исчерпан лимит запросов GitHub. Повторите позже или импортируйте локальный файл."));
                        break;
                    }
                    last_error = Some(anyhow::anyhow!("HTTP {status} для {url}"));
                    let retryable = status == reqwest::StatusCode::TOO_MANY_REQUESTS
                        || status.is_server_error();
                    if !retryable {
                        break;
                    }
                }
                Err(error) => last_error = Some(error.into()),
            }
            tokio::time::sleep(Duration::from_millis(400 * (u64::from(attempt) + 1))).await;
        }
        if let Some(entry) = cached {
            log::warn!(
                "не удалось обновить {url}: {}; используется кэш",
                last_error
                    .as_ref()
                    .map(|error| format!("{error:#}"))
                    .unwrap_or_else(|| "нет ответа".to_string())
            );
            return serde_json::from_str(&entry.body)
                .with_context(|| format!("некорректный кэш JSON: {url}"));
        }
        Err(last_error.unwrap_or_else(|| anyhow::anyhow!("не удалось скачать {url}")))
    }

    /// GET с произвольным статусом ответа — для OAuth и профилей, где 4xx
    /// содержит полезное тело.
    pub async fn get_with_status(&self, url: &str, bearer: Option<&str>) -> Result<(u16, Vec<u8>)> {
        let mut request = self.client.get(url);
        if let Some(token) = bearer {
            request = request.bearer_auth(token);
        }
        let response = request.send().await?;
        let status = response.status().as_u16();
        Ok((status, response.bytes().await?.to_vec()))
    }

    pub async fn post_form_status(
        &self,
        url: &str,
        form: &HashMap<&str, String>,
    ) -> Result<(u16, Vec<u8>)> {
        let response = self.client.post(url).form(form).send().await?;
        let status = response.status().as_u16();
        Ok((status, response.bytes().await?.to_vec()))
    }

    pub async fn post_json_status(
        &self,
        url: &str,
        body: &serde_json::Value,
    ) -> Result<(u16, Vec<u8>)> {
        let response = self.client.post(url).json(body).send().await?;
        let status = response.status().as_u16();
        Ok((status, response.bytes().await?.to_vec()))
    }

    /// Скачивает файл, если его нет, размер отличается или не совпал хэш.
    ///
    /// Возвращает `true`, если файл был реально скачан. Уже лежащий файл
    /// проверяется по размеру и хэшу; результат проверки кэшируется по
    /// размеру и mtime, чтобы не пересчитывать все ассеты при каждом запуске.
    pub async fn download(
        &self,
        spec: &FileSpec,
        destination: &Path,
        progress: &Progress,
    ) -> Result<bool> {
        if progress.is_cancelled() {
            bail!("Операция отменена");
        }
        if let Ok(metadata) = std::fs::metadata(destination) {
            let size_matches = spec.size.map(|size| metadata.len() == size).unwrap_or(true);
            if size_matches {
                let trusted = match &spec.hash {
                    Some(hash) => {
                        let modified = metadata
                            .modified()
                            .ok()
                            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                            .map(|duration| duration.as_nanos() as u64)
                            .unwrap_or(0);
                        self.verify_existing(destination, hash, metadata.len(), modified)
                    }
                    None => true,
                };
                if trusted {
                    progress.add(metadata.len());
                    return Ok(false);
                }
            }
        }

        if let Some(parent) = destination.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }

        let mut last_error = None;
        for attempt in 0..3u32 {
            if progress.is_cancelled() {
                last_error = Some(anyhow::anyhow!("Операция отменена"));
                break;
            }
            match self.try_download(spec, destination, progress).await {
                Ok(()) => {
                    if let Some(hash) = &spec.hash {
                        if let Ok(metadata) = std::fs::metadata(destination) {
                            let modified = metadata
                                .modified()
                                .ok()
                                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                                .map(|duration| duration.as_nanos() as u64)
                                .unwrap_or(0);
                            self.remember_verified(
                                destination.to_string_lossy().to_string(),
                                metadata.len(),
                                modified,
                                hash.value.clone(),
                            );
                        }
                    }
                    return Ok(true);
                }
                Err(error) => {
                    if progress.is_cancelled() {
                        last_error = Some(anyhow::anyhow!("Операция отменена"));
                        break;
                    }
                    last_error = Some(error);
                    let delay = Duration::from_millis(500 * (u64::from(attempt) + 1));
                    tokio::select! {
                        _ = progress.cancelled() => {
                            last_error = Some(anyhow::anyhow!("Операция отменена"));
                            break;
                        }
                        _ = tokio::time::sleep(delay) => {}
                    }
                }
            }
        }
        let _ = tokio::fs::remove_file(
            destination.with_extension(format!("part-{}", std::process::id())),
        )
        .await;
        Err(last_error.unwrap_or_else(|| anyhow::anyhow!("не удалось скачать {}", spec.url)))
    }

    async fn try_download(
        &self,
        spec: &FileSpec,
        destination: &Path,
        progress: &Progress,
    ) -> Result<()> {
        if progress.is_cancelled() {
            bail!("Операция отменена");
        }
        let tmp = destination.with_extension(format!("part-{}", std::process::id()));
        let existing = tokio::fs::metadata(&tmp)
            .await
            .map(|metadata| metadata.len())
            .unwrap_or(0);
        let mut request = self.client.get(&spec.url);
        if existing > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={existing}-"));
        }
        let response = request.send().await?;
        let status = response.status();
        let complete = status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE
            && spec.size == Some(existing)
            && existing > 0;
        if !complete && !status.is_success() {
            bail!("HTTP {} для {}", status, spec.url);
        }
        let resume = status == reqwest::StatusCode::PARTIAL_CONTENT && existing > 0;
        let mut guard = ProgressGuard::new(progress);
        if resume || complete {
            guard.add(existing);
        }
        if resume {
            if let Some(range) = response
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|value| value.to_str().ok())
            {
                if !range.starts_with(&format!("bytes {existing}-")) {
                    bail!("сервер вернул неверный диапазон: {range}");
                }
            }
        }

        let mut hasher = RunningHash::new(spec.hash.as_ref());
        if (resume || complete) && spec.hash.is_some() {
            let mut partial = tokio::fs::File::open(&tmp).await?;
            let mut buffer = vec![0u8; 128 * 1024];
            loop {
                let read = tokio::io::AsyncReadExt::read(&mut partial, &mut buffer).await?;
                if read == 0 {
                    break;
                }
                hasher.update(&buffer[..read]);
            }
        }

        let mut written = if resume || complete { existing } else { 0 };

        if !complete {
            let mut file = if resume {
                tokio::fs::OpenOptions::new()
                    .append(true)
                    .open(&tmp)
                    .await
                    .with_context(|| format!("не удалось открыть {}", tmp.display()))?
            } else {
                tokio::fs::File::create(&tmp)
                    .await
                    .with_context(|| format!("не удалось создать {}", tmp.display()))?
            };
            let mut stream = response.bytes_stream();
            while let Some(chunk) = stream.next().await {
                if progress.is_cancelled() {
                    bail!("Операция отменена");
                }
                let chunk = chunk?;
                file.write_all(&chunk).await?;
                hasher.update(&chunk);
                written += chunk.len() as u64;
                guard.add(chunk.len() as u64);
            }
            file.flush().await?;
            drop(file);
        }

        if let Some(expected) = spec.size {
            if written != expected {
                let _ = tokio::fs::remove_file(&tmp).await;
                bail!("размер {} не совпал: {written} вместо {expected}", spec.url);
            }
        }
        if let Some(hash) = &spec.hash {
            let actual = hasher.finish();
            if !actual.eq_ignore_ascii_case(&hash.value) {
                let _ = tokio::fs::remove_file(&tmp).await;
                bail!("{} не совпал для {}", hash_name(hash.kind), spec.url);
            }
        }

        if destination.exists() {
            // На Windows rename поверх существующего файла в некоторых
            // случаях недоступен.
            let _ = tokio::fs::remove_file(destination).await;
        }
        tokio::fs::rename(&tmp, destination)
            .await
            .with_context(|| format!("не удалось сохранить {}", destination.display()))?;
        guard.disarm();
        Ok(())
    }

    pub async fn download_many(
        &self,
        items: Vec<(FileSpec, PathBuf)>,
        concurrency: usize,
        progress: &Progress,
    ) -> Result<()> {
        let http = self.clone();
        let shared = progress.clone();
        let partials: Vec<PathBuf> = items
            .iter()
            .map(|(_, path)| path.with_extension(format!("part-{}", std::process::id())))
            .collect();
        let stream = futures_util::stream::iter(items.into_iter().map(move |(spec, path)| {
            let http = http.clone();
            let progress = shared.clone();
            async move { http.download(&spec, &path, &progress).await }
        }));
        futures_util::pin_mut!(stream);
        let mut stream = stream.buffer_unordered(concurrency.max(1));
        while let Some(result) = stream.next().await {
            if let Err(error) = result {
                // Остальные загрузки могли успеть создать `.part-*`;
                // дождёмся освобождения handles и уберём их.
                cleanup_partials_later(partials.clone());
                self.flush_verify_cache();
                return Err(error);
            }
            if progress.is_cancelled() {
                cleanup_partials_later(partials.clone());
                self.flush_verify_cache();
                bail!("Операция отменена");
            }
        }
        progress.finish();
        self.flush_verify_cache();
        Ok(())
    }
}

/// Удаляет частичные файлы после отмены, когда задачи уже отпустили handles.
fn cleanup_partials_later(paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(150)).await;
        for path in paths {
            let _ = tokio::fs::remove_file(&path).await;
        }
    });
}

/// Откатывает добавленные байты, если попытка загрузки завершилась ошибкой.
struct ProgressGuard<'a> {
    progress: &'a Progress,
    added: u64,
    armed: bool,
}

impl<'a> ProgressGuard<'a> {
    fn new(progress: &'a Progress) -> Self {
        Self {
            progress,
            added: 0,
            armed: true,
        }
    }

    fn add(&mut self, bytes: u64) {
        self.progress.add(bytes);
        self.added = self.added.saturating_add(bytes);
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for ProgressGuard<'_> {
    fn drop(&mut self) {
        if self.armed && self.added > 0 {
            self.progress.sub(self.added);
        }
    }
}

enum RunningHash {
    Sha1(sha1::Sha1),
    Sha256(sha2::Sha256),
    Sha512(sha2::Sha512),
    None,
}

impl RunningHash {
    fn new(hash: Option<&Hash>) -> Self {
        match hash.map(|value| value.kind) {
            Some(HashKind::Sha1) => Self::Sha1(<sha1::Sha1 as sha1::Digest>::new()),
            Some(HashKind::Sha256) => Self::Sha256(<sha2::Sha256 as sha1::Digest>::new()),
            Some(HashKind::Sha512) => Self::Sha512(<sha2::Sha512 as sha1::Digest>::new()),
            None => Self::None,
        }
    }

    fn update(&mut self, bytes: &[u8]) {
        use sha1::Digest;
        match self {
            Self::Sha1(hasher) => hasher.update(bytes),
            Self::Sha256(hasher) => hasher.update(bytes),
            Self::Sha512(hasher) => hasher.update(bytes),
            Self::None => {}
        }
    }

    fn finish(self) -> String {
        use sha1::Digest;
        match self {
            Self::Sha1(hasher) => hex::encode(hasher.finalize()),
            Self::Sha256(hasher) => hex::encode(hasher.finalize()),
            Self::Sha512(hasher) => hex::encode(hasher.finalize()),
            Self::None => String::new(),
        }
    }
}

fn hash_name(kind: HashKind) -> &'static str {
    match kind {
        HashKind::Sha1 => "SHA-1",
        HashKind::Sha256 => "SHA-256",
        HashKind::Sha512 => "SHA-512",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hashes::sha256_hex;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::SystemTime;

    fn serve(body: Vec<u8>) -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0u8; 4096];
            let count = stream.read(&mut buffer).unwrap();
            let request = String::from_utf8_lossy(&buffer[..count]).to_ascii_lowercase();
            let start = request
                .lines()
                .find_map(|line| {
                    line.strip_prefix("range: bytes=")
                        .and_then(|value| value.trim_end_matches('-').parse::<usize>().ok())
                })
                .unwrap_or(0)
                .min(body.len());
            let response = if start > 0 {
                format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                    body.len() - start,
                    start,
                    body.len() - 1,
                    body.len()
                )
            } else {
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                    body.len()
                )
            };
            stream.write_all(response.as_bytes()).unwrap();
            stream.write_all(&body[start..]).unwrap();
        });
        (format!("http://{address}/file.bin"), handle)
    }

    #[tokio::test]
    async fn limited_get_rejects_large_body() {
        let body = vec![b'x'; 1024];
        let http = Http::new().unwrap();
        let (url, server) = serve(body.clone());
        assert!(http.get_bytes_limited(&url, 100).await.is_err());
        server.join().unwrap();
        let (url, server) = serve(body.clone());
        assert_eq!(http.get_bytes_limited(&url, 2048).await.unwrap(), body);
        server.join().unwrap();
    }

    #[tokio::test]
    async fn canceled_downloads_remove_partials_later() {
        let dir = std::env::temp_dir().join(format!(
            "okruga-http-cleanup-{}-{}",
            std::process::id(),
            crate::hashes::now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let first = dir.join("a.bin.part-1");
        let second = dir.join("b.bin.part-1");
        std::fs::write(&first, b"partial").unwrap();
        std::fs::write(&second, b"partial").unwrap();
        cleanup_partials_later(vec![first.clone(), second.clone()]);
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(!first.exists());
        assert!(!second.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn canceled_download_stops_immediately() {
        let progress = Progress::silent();
        progress.begin(10, "cancel");
        progress.cancel();
        let http = Http::new().unwrap();
        let dir = std::env::temp_dir().join(format!(
            "okruga-http-cancel-{}-{}",
            std::process::id(),
            crate::hashes::now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let error = http
            .download(
                &FileSpec::new("http://127.0.0.1:9/never"),
                &dir.join("file.bin"),
                &progress,
            )
            .await
            .unwrap_err();
        assert!(format!("{error:#}").contains("отменена"), "{error:#}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn cancel_mid_download_stops_and_removes_partial() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut buffer = [0u8; 2048];
            let _ = stream.read(&mut buffer);
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 1000000\r\nConnection: close\r\n\r\n",
            );
            for _ in 0..100 {
                if stream.write_all(&[b'x'; 16 * 1024]).is_err() {
                    break;
                }
                let _ = stream.flush();
                std::thread::sleep(Duration::from_millis(10));
            }
        });

        let progress = Progress::silent();
        progress.begin(1_000_000, "slow");
        let cancel = progress.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(80)).await;
            cancel.cancel();
        });

        let dir = std::env::temp_dir().join(format!(
            "okruga-http-cancel-mid-{}-{}",
            std::process::id(),
            crate::hashes::now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("file.bin");
        let error = Http::new()
            .unwrap()
            .download(
                &FileSpec::new(format!("http://{address}/slow")),
                &path,
                &progress,
            )
            .await
            .unwrap_err();
        assert!(format!("{error:#}").contains("отменена"), "{error:#}");
        assert!(!path.exists());
        assert!(std::fs::read_dir(&dir).unwrap().next().is_none());
        server.join().ok();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn resumes_partial_download_and_verifies_hash() {
        let body = b"hello resumable world, this is a test payload".to_vec();
        let (url, server) = serve(body.clone());
        let dir = std::env::temp_dir().join(format!("okruga-http-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let destination = dir.join("resume.bin");
        let part = destination.with_extension(format!("part-{}", std::process::id()));
        std::fs::write(&part, &body[..7]).unwrap();

        let http = Http::new().unwrap();
        let spec = FileSpec::new(&url)
            .size(Some(body.len() as u64))
            .hash(Some(Hash::new(HashKind::Sha256, sha256_hex(&body))));
        let progress = Progress::silent();
        let downloaded = http.download(&spec, &destination, &progress).await.unwrap();
        assert!(downloaded);
        assert_eq!(std::fs::read(&destination).unwrap(), body);
        assert_eq!(progress.done(), body.len() as u64);
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn progress_guard_rolls_back_unless_disarmed() {
        let progress = Progress::silent();
        progress.begin(100, "test");
        {
            let mut guard = ProgressGuard::new(&progress);
            guard.add(30);
        }
        assert_eq!(progress.done(), 0);
        {
            let mut guard = ProgressGuard::new(&progress);
            guard.add(40);
            guard.disarm();
        }
        assert_eq!(progress.done(), 40);
    }

    #[tokio::test]
    async fn verifies_existing_hash_and_redownloads_on_mismatch() {
        use crate::hashes::sha1_hex;

        let body = b"correct payload for hash verification".to_vec();
        let wrong = vec![b'x'; body.len()];
        let (url, server) = serve(body.clone());
        let dir = std::env::temp_dir().join(format!(
            "okruga-verify-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let destination = dir.join("asset.bin");
        std::fs::write(&destination, &wrong).unwrap();
        let cache = dir.join("verified.json");

        let http = Http::new().unwrap();
        http.use_verify_cache(&cache);
        let spec = FileSpec::new(&url)
            .size(Some(body.len() as u64))
            .hash(Some(Hash::new(HashKind::Sha1, sha1_hex(&body))));
        let progress = Progress::silent();
        assert!(http.download(&spec, &destination, &progress).await.unwrap());
        assert_eq!(std::fs::read(&destination).unwrap(), body);
        http.flush_verify_cache();
        assert!(cache.is_file());

        // Второй клиент должен доверять файлу из кэша и не ходить в сеть.
        let cached = Http::new().unwrap();
        cached.use_verify_cache(&cache);
        let progress = Progress::silent();
        assert!(!cached
            .download(&spec, &destination, &progress)
            .await
            .unwrap());

        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn json_cache_uses_etag_and_304() {
        use std::sync::{Arc, Mutex};

        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen_server = seen.clone();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let first = b"{\"value\":1}";
            let second = b"{\"value\":2}";
            for index in 0..4 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buffer = [0u8; 4096];
                let read = stream.read(&mut buffer).unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).to_ascii_lowercase();
                seen_server.lock().unwrap().push(request.clone());
                let response = match index {
                    0 => format!(
                        "HTTP/1.1 200 OK\r\nETag: \"v1\"\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        first.len()
                    ),
                    1 => "HTTP/1.1 304 Not Modified\r\nETag: \"v1\"\r\nConnection: close\r\n\r\n"
                        .to_string(),
                    2 => format!(
                        "HTTP/1.1 200 OK\r\nETag: \"v2\"\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        second.len()
                    ),
                    _ => "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .to_string(),
                };
                stream.write_all(response.as_bytes()).unwrap();
                if index == 0 {
                    stream.write_all(first).unwrap();
                } else if index == 2 {
                    stream.write_all(second).unwrap();
                }
                stream.flush().unwrap();
            }
        });

        let dir = std::env::temp_dir().join(format!(
            "okruga-etag-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let cache = dir.join("tree.json");
        let url = format!("http://{address}/tree");
        let http = Http::new().unwrap();
        let first: serde_json::Value = http.get_json_cached(&url, &cache).await.unwrap();
        assert_eq!(first["value"], 1);
        assert!(cache.is_file());
        let second: serde_json::Value = http.get_json_cached(&url, &cache).await.unwrap();
        assert_eq!(second["value"], 1);
        let third: serde_json::Value = http.get_json_cached(&url, &cache).await.unwrap();
        assert_eq!(third["value"], 2);
        // 403 (лимит GitHub) — возвращается последний удачный ответ из кэша.
        let fourth: serde_json::Value = http.get_json_cached(&url, &cache).await.unwrap();
        assert_eq!(fourth["value"], 2);

        let seen = seen.lock().unwrap();
        assert!(!seen[0].contains("if-none-match"));
        assert!(seen[1].contains("if-none-match: \"v1\""), "{}", seen[1]);
        assert!(seen[2].contains("if-none-match: \"v1\""), "{}", seen[2]);
        assert!(seen[3].contains("if-none-match: \"v2\""), "{}", seen[3]);

        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn failed_batch_download_cleans_partials() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_server = stop.clone();
        let server = std::thread::spawn(move || {
            while !stop_server.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        std::thread::spawn(move || {
                            let mut buffer = [0u8; 2048];
                            let read = stream.read(&mut buffer).unwrap_or(0);
                            let request = String::from_utf8_lossy(&buffer[..read]).to_string();
                            if request.starts_with("GET /slow.jar") {
                                let head = b"HTTP/1.1 200 OK\r\nContent-Length: 5000000\r\nConnection: close\r\n\r\n";
                                let _ = stream.write_all(head);
                                let _ = stream.write_all(&[b'x'; 65536]);
                                let _ = stream.flush();
                                std::thread::sleep(Duration::from_millis(100));
                            } else {
                                let _ = stream.write_all(
                                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                                );
                                let _ = stream.flush();
                            }
                        });
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        let dir = std::env::temp_dir().join(format!(
            "okruga-partials-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let http = Http::new().unwrap();
        let items = vec![
            (
                FileSpec::new(format!("http://{address}/ok.jar")),
                dir.join("ok.jar"),
            ),
            (
                FileSpec::new(format!("http://{address}/slow.jar")),
                dir.join("slow.jar"),
            ),
        ];
        let error = http
            .download_many(items, 2, &Progress::silent())
            .await
            .unwrap_err();
        // Ошибка может прийти от любого из двух параллельных запросов.
        let _ = format!("{error:#}");
        tokio::time::sleep(Duration::from_millis(500)).await;
        stop.store(true, Ordering::Relaxed);
        server.join().unwrap();
        let leftovers: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .filter(|name| name.contains(".part-"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "остались частичные файлы: {leftovers:?}"
        );
        assert!(!dir.join("ok.jar").exists());
        assert!(!dir.join("slow.jar").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn cancel_interrupts_retry_backoff() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buffer = [0u8; 1024];
                let _ = stream.read(&mut buffer);
                let _ = stream.write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
                let _ = stream.flush();
            }
        });
        let dir = std::env::temp_dir().join(format!(
            "okruga-retry-cancel-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let http = Http::new().unwrap();
        let progress = Progress::silent();
        let cancel = progress.clone();
        let cancel_task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            cancel.cancel();
        });
        let started = std::time::Instant::now();
        let spec = FileSpec::new(format!("http://{address}/missing.jar"));
        let error = http
            .download(&spec, &dir.join("missing.jar"), &progress)
            .await
            .unwrap_err();
        let elapsed = started.elapsed();
        cancel_task.await.unwrap();
        assert!(format!("{error:#}").contains("отменена"), "{error:#}");
        assert!(
            elapsed < Duration::from_millis(400),
            "пауза ретрая не прервалась: {elapsed:?}"
        );
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
