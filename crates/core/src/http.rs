//! HTTP-слой: ретраи, параллельные загрузки, проверка размера и хэша,
//! атомарная запись через временный файл.

use crate::hashes::{hash_file, HashKind};
use crate::progress::Progress;
use anyhow::{bail, Context, Result};
use futures_util::StreamExt;
use serde::de::DeserializeOwned;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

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
        Ok(Self { client })
    }

    pub async fn get_bytes(&self, url: &str) -> Result<Vec<u8>> {
        let mut last_error = None;
        for attempt in 0..3u32 {
            match self.client.get(url).send().await {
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

    pub async fn get_json<T: DeserializeOwned>(&self, url: &str) -> Result<T> {
        let bytes = self.get_bytes(url).await?;
        serde_json::from_slice(&bytes).with_context(|| format!("некорректный JSON: {url}"))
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

    /// Скачивает файл, если его нет или размер отличается.
    ///
    /// Возвращает `true`, если файл был реально скачан. Уже лежащий файл
    /// проверяется по размеру (быстро); хэш проверяется для скачанных байтов.
    /// Для маленьких файлов без размера проверяется и хэш существующего файла.
    pub async fn download(
        &self,
        spec: &FileSpec,
        destination: &Path,
        progress: &Progress,
    ) -> Result<bool> {
        if let Ok(metadata) = std::fs::metadata(destination) {
            let size_matches = spec.size.map(|size| metadata.len() == size).unwrap_or(true);
            if size_matches {
                let trusted = match (&spec.hash, spec.size) {
                    (Some(hash), None) => hash_file(destination, hash.kind)
                        .map(|actual| actual.eq_ignore_ascii_case(&hash.value))
                        .unwrap_or(false),
                    _ => true,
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
            match self.try_download(spec, destination, progress).await {
                Ok(()) => return Ok(true),
                Err(error) => {
                    last_error = Some(error);
                    tokio::time::sleep(Duration::from_millis(500 * (u64::from(attempt) + 1))).await;
                }
            }
        }
        Err(last_error.unwrap_or_else(|| anyhow::anyhow!("не удалось скачать {}", spec.url)))
    }

    async fn try_download(
        &self,
        spec: &FileSpec,
        destination: &Path,
        progress: &Progress,
    ) -> Result<()> {
        let response = self.client.get(&spec.url).send().await?;
        if !response.status().is_success() {
            bail!("HTTP {} для {}", response.status(), spec.url);
        }

        let tmp = destination.with_extension(format!("part-{}", std::process::id()));
        let mut file = tokio::fs::File::create(&tmp)
            .await
            .with_context(|| format!("не удалось создать {}", tmp.display()))?;
        let mut hasher = RunningHash::new(spec.hash.as_ref());
        let mut written = 0u64;

        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            file.write_all(&chunk).await?;
            hasher.update(&chunk);
            written += chunk.len() as u64;
            progress.add(chunk.len() as u64);
        }
        file.flush().await?;
        drop(file);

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
        let stream = futures_util::stream::iter(items.into_iter().map(move |(spec, path)| {
            let http = http.clone();
            let progress = shared.clone();
            async move { http.download(&spec, &path, &progress).await }
        }));
        futures_util::pin_mut!(stream);
        let mut stream = stream.buffer_unordered(concurrency.max(1));
        while let Some(result) = stream.next().await {
            result?;
        }
        progress.finish();
        Ok(())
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
