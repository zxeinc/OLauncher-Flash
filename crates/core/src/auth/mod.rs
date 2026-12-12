//! Аккаунты: офлайн, Microsoft, Ely.by. Хранилище — `accounts.json`.

pub mod ely;
pub mod microsoft;

use crate::hashes::{now_secs, offline_uuid};
use crate::launch::LaunchAccount;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const KEYRING_SERVICE: &str = "OkrugaLauncher";
/// Windows generic credential blob ограничен 2560 байтами; храним токены
/// кусками по 1000 символов (UTF-16 — не больше 2000 байт на запись).
const CHUNK_CHARS: usize = 1000;

trait SecretStore: Send + Sync {
    fn set(&self, id: &str, secret: &str) -> Result<()>;
    fn get(&self, id: &str) -> Result<Option<String>>;
    fn delete(&self, id: &str) -> Result<()>;
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct TokenBundle {
    #[serde(default)]
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
}

fn chunk_secret(secret: &str) -> Vec<String> {
    let chars: Vec<char> = secret.chars().collect();
    if chars.is_empty() {
        return vec![String::new()];
    }
    chars
        .chunks(CHUNK_CHARS)
        .map(|chunk| chunk.iter().collect())
        .collect()
}

fn parse_meta(meta: &str) -> Option<(String, usize)> {
    let mut parts = meta.split(':');
    if parts.next()? != "v1" {
        return None;
    }
    let generation = parts.next()?.to_string();
    if generation.is_empty() || !generation.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let count: usize = parts.next()?.parse().ok()?;
    if count == 0 || count > 1024 {
        return None;
    }
    if parts.next().is_some() {
        return None;
    }
    Some((generation, count))
}

fn new_generation() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("{nanos:x}{:x}", COUNTER.fetch_add(1, Ordering::Relaxed))
}

#[cfg(windows)]
fn keyring_entry(user: &str) -> Result<keyring::Entry> {
    keyring::Entry::new(KEYRING_SERVICE, user)
        .map_err(|error| anyhow::anyhow!("системное хранилище паролей: {error}"))
}

#[cfg(windows)]
fn meta_user(id: &str) -> String {
    format!("account:{id}:meta")
}

#[cfg(windows)]
fn chunk_user(id: &str, generation: &str, index: usize) -> String {
    format!("account:{id}:g{generation}:{index}")
}

#[cfg(windows)]
fn legacy_user(id: &str) -> String {
    format!("account:{id}")
}

#[cfg(windows)]
struct OsSecrets;

#[cfg(windows)]
impl OsSecrets {
    fn read_meta(id: &str) -> Result<Option<String>> {
        let entry = keyring_entry(&meta_user(id))?;
        match entry.get_password() {
            Ok(meta) => Ok(Some(meta)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(anyhow::anyhow!(
                "не удалось прочитать токены из хранилища Windows: {error}"
            )),
        }
    }

    fn delete_entry(user: &str) {
        if let Ok(entry) = keyring_entry(user) {
            let _ = entry.delete_credential();
        }
    }
}

#[cfg(windows)]
impl SecretStore for OsSecrets {
    fn set(&self, id: &str, secret: &str) -> Result<()> {
        let generation = new_generation();
        let chunks = chunk_secret(secret);
        let previous = Self::read_meta(id).ok().flatten();

        for (index, chunk) in chunks.iter().enumerate() {
            let user = chunk_user(id, &generation, index);
            let result = keyring_entry(&user).and_then(|entry| {
                entry.set_password(chunk).map_err(|error| {
                    anyhow::anyhow!("не удалось сохранить токен в хранилище Windows: {error}")
                })
            });
            if let Err(error) = result {
                for index in 0..=index {
                    Self::delete_entry(&chunk_user(id, &generation, index));
                }
                return Err(error);
            }
        }

        let meta = format!("v1:{generation}:{}", chunks.len());
        let result = keyring_entry(&meta_user(id)).and_then(|entry| {
            entry.set_password(&meta).map_err(|error| {
                anyhow::anyhow!("не удалось сохранить токен в хранилище Windows: {error}")
            })
        });
        if let Err(error) = result {
            for index in 0..chunks.len() {
                Self::delete_entry(&chunk_user(id, &generation, index));
            }
            return Err(error);
        }

        if let Some((old_generation, count)) = previous.as_deref().and_then(parse_meta) {
            for index in 0..count {
                Self::delete_entry(&chunk_user(id, &old_generation, index));
            }
        }
        Self::delete_entry(&legacy_user(id));
        Ok(())
    }

    fn get(&self, id: &str) -> Result<Option<String>> {
        let Some(meta) = Self::read_meta(id)? else {
            return Ok(None);
        };
        let Some((generation, count)) = parse_meta(&meta) else {
            let _ = self.delete(id);
            return Ok(None);
        };
        let mut secret = String::new();
        for index in 0..count {
            let entry = keyring_entry(&chunk_user(id, &generation, index))?;
            match entry.get_password() {
                Ok(chunk) => secret.push_str(&chunk),
                Err(keyring::Error::NoEntry) => {
                    let _ = self.delete(id);
                    return Ok(None);
                }
                Err(error) => {
                    return Err(anyhow::anyhow!(
                        "не удалось прочитать токен из хранилища Windows: {error}"
                    ));
                }
            }
        }
        Ok(Some(secret))
    }

    fn delete(&self, id: &str) -> Result<()> {
        if let Some((generation, count)) = Self::read_meta(id)
            .ok()
            .flatten()
            .as_deref()
            .and_then(parse_meta)
        {
            for index in 0..count {
                Self::delete_entry(&chunk_user(id, &generation, index));
            }
        }
        Self::delete_entry(&meta_user(id));
        Self::delete_entry(&legacy_user(id));
        Ok(())
    }
}

#[cfg(not(windows))]
struct OsSecrets;

#[cfg(not(windows))]
impl SecretStore for OsSecrets {
    fn set(&self, _id: &str, _secret: &str) -> Result<()> {
        anyhow::bail!("системное хранилище паролей недоступно на этой ОС")
    }

    fn get(&self, _id: &str) -> Result<Option<String>> {
        Ok(None)
    }

    fn delete(&self, _id: &str) -> Result<()> {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccountKind {
    Offline,
    Microsoft,
    Ely,
}

impl AccountKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Offline => "Офлайн",
            Self::Microsoft => "Microsoft",
            Self::Ely => "Ely.by",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub name: String,
    pub kind: AccountKind,
    pub uuid: String,
    #[serde(default)]
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_at: Option<u64>,
    /// OAuth client id, которым получен аккаунт: нужен для refresh.
    #[serde(default)]
    pub client_id: Option<String>,
    #[serde(default)]
    pub skin: Option<String>,
}

impl Account {
    pub fn offline(name: &str) -> Self {
        let uuid = offline_uuid(name);
        Self {
            id: uuid.clone(),
            name: name.to_string(),
            kind: AccountKind::Offline,
            uuid,
            access_token: "0".to_string(),
            refresh_token: None,
            expires_at: None,
            client_id: None,
            skin: None,
        }
    }

    pub fn launch(&self) -> LaunchAccount {
        LaunchAccount {
            name: self.name.clone(),
            uuid: self.uuid.clone(),
            access_token: self.access_token.clone(),
            user_type: match self.kind {
                AccountKind::Microsoft => "msa".to_string(),
                AccountKind::Ely => "legacy".to_string(),
                AccountKind::Offline => "legacy".to_string(),
            },
            xuid: None,
            client_id: self.client_id.clone(),
        }
    }

    pub fn is_expired(&self) -> bool {
        matches!(self.kind, AccountKind::Microsoft | AccountKind::Ely)
            && self
                .expires_at
                .map(|expires| expires < now_secs() + 60)
                .unwrap_or(true)
    }

    pub fn needs_refresh(&self) -> bool {
        self.refresh_token.is_some() && self.is_expired()
    }
}

/// Хранилище аккаунтов с атомарной записью. Токены Microsoft/Ely.by
/// сохраняются в системном хранилище паролей; при его недоступности остаётся
/// безопасный fallback в `accounts.json`.
pub struct AccountStore {
    path: PathBuf,
    accounts: Vec<Account>,
    secrets: Box<dyn SecretStore>,
    tokens_secure: AtomicBool,
}

impl AccountStore {
    pub fn load(path: impl Into<PathBuf>) -> Self {
        Self::load_with_secrets(path, Box::new(OsSecrets))
    }

    fn load_with_secrets(path: impl Into<PathBuf>, secrets: Box<dyn SecretStore>) -> Self {
        let path = path.into();
        let mut accounts = crate::files::read_json::<Vec<Account>>(&path).unwrap_or_default();
        let mut migrated = false;
        let mut secure = true;
        for account in &mut accounts {
            if account.kind == AccountKind::Offline {
                continue;
            }
            let plaintext = !account.access_token.is_empty() || account.refresh_token.is_some();
            if plaintext {
                let bundle = TokenBundle {
                    access_token: account.access_token.clone(),
                    refresh_token: account.refresh_token.clone(),
                };
                match serde_json::to_string(&bundle) {
                    Ok(secret) => match secrets.set(&account.id, &secret) {
                        Ok(()) => migrated = true,
                        Err(_) => secure = false,
                    },
                    Err(_) => secure = false,
                }
            } else {
                match secrets.get(&account.id) {
                    Ok(Some(secret)) => {
                        if let Ok(bundle) = serde_json::from_str::<TokenBundle>(&secret) {
                            account.access_token = bundle.access_token;
                            account.refresh_token = bundle.refresh_token;
                        }
                    }
                    Ok(None) => {}
                    Err(_) => secure = false,
                }
            }
        }
        let store = Self {
            path,
            accounts,
            secrets,
            tokens_secure: AtomicBool::new(secure),
        };
        if migrated {
            let _ = store.save();
        }
        store
    }

    /// Токены последних Microsoft/Ely-аккаунтов действительно ушли в
    /// системное хранилище, а не остались в plaintext-файле.
    pub fn tokens_secure(&self) -> bool {
        self.tokens_secure.load(Ordering::Relaxed)
    }

    pub fn accounts(&self) -> &[Account] {
        &self.accounts
    }

    pub fn get(&self, id: &str) -> Option<&Account> {
        self.accounts.iter().find(|account| account.id == id)
    }

    pub fn selected(&self, id: Option<&str>) -> Option<&Account> {
        id.and_then(|id| self.get(id))
            .or_else(|| self.accounts.first())
    }

    pub fn add(&mut self, account: Account) -> Result<()> {
        if let Some(existing) = self
            .accounts
            .iter_mut()
            .find(|existing| existing.id == account.id)
        {
            *existing = account;
        } else {
            self.accounts.push(account);
        }
        self.save()
    }

    pub fn remove(&mut self, id: &str) -> Result<()> {
        self.accounts.retain(|account| account.id != id);
        self.save()?;
        let _ = self.secrets.delete(id);
        Ok(())
    }

    pub fn save(&self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut persisted = self.accounts.clone();
        let mut secure = true;
        for account in &mut persisted {
            if account.kind == AccountKind::Offline {
                continue;
            }
            if account.access_token.is_empty() && account.refresh_token.is_none() {
                continue;
            }
            let bundle = TokenBundle {
                access_token: account.access_token.clone(),
                refresh_token: account.refresh_token.clone(),
            };
            let secret = match serde_json::to_string(&bundle) {
                Ok(secret) => secret,
                Err(_) => {
                    secure = false;
                    continue;
                }
            };
            if self.secrets.set(&account.id, &secret).is_ok() {
                // В файл токены не пишем; при ошибке keyring остаётся fallback.
                account.access_token.clear();
                account.refresh_token = None;
            } else {
                secure = false;
            }
        }
        self.tokens_secure.store(secure, Ordering::Relaxed);
        let text = serde_json::to_string_pretty(&persisted)?;
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, text).context("не удалось записать accounts.json")?;
        std::fs::rename(&tmp, &self.path).context("не удалось заменить accounts.json")?;
        Ok(())
    }
}

pub fn store_path(paths: &crate::paths::Paths) -> PathBuf {
    paths.accounts_file()
}

/// Обновляет истёкший токен аккаунта Microsoft/Ely.by.
pub async fn refresh(http: &crate::http::Http, account: &Account) -> Result<Account> {
    if account.kind == AccountKind::Offline {
        return Ok(account.clone());
    }
    let client_id = account
        .client_id
        .clone()
        .context("у аккаунта нет OAuth client id")?;
    let refresh_token = account
        .refresh_token
        .clone()
        .context("у аккаунта нет refresh-токена")?;
    match account.kind {
        AccountKind::Microsoft => microsoft::refresh(http, &client_id, &refresh_token).await,
        AccountKind::Ely => ely::refresh(http, &client_id, &refresh_token).await,
        AccountKind::Offline => Ok(account.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct MemorySecrets {
        values: Arc<Mutex<HashMap<String, String>>>,
    }

    impl SecretStore for MemorySecrets {
        fn set(&self, id: &str, secret: &str) -> Result<()> {
            self.values
                .lock()
                .unwrap()
                .insert(id.to_string(), secret.to_string());
            Ok(())
        }

        fn get(&self, id: &str) -> Result<Option<String>> {
            Ok(self.values.lock().unwrap().get(id).cloned())
        }

        fn delete(&self, id: &str) -> Result<()> {
            self.values.lock().unwrap().remove(id);
            Ok(())
        }
    }

    struct FailingSecrets;

    impl SecretStore for FailingSecrets {
        fn set(&self, _id: &str, _secret: &str) -> Result<()> {
            anyhow::bail!("keyring unavailable")
        }

        fn get(&self, _id: &str) -> Result<Option<String>> {
            Ok(None)
        }

        fn delete(&self, _id: &str) -> Result<()> {
            Ok(())
        }
    }

    fn microsoft_account() -> Account {
        Account {
            id: "ms-1".to_string(),
            name: "Steve".to_string(),
            kind: AccountKind::Microsoft,
            uuid: "00000000-0000-0000-0000-000000000001".to_string(),
            access_token: "access-secret".to_string(),
            refresh_token: Some("refresh-secret".to_string()),
            expires_at: Some(1),
            client_id: Some("client".to_string()),
            skin: None,
        }
    }

    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "okruga-accounts-{}-{}-{}",
            name,
            std::process::id(),
            now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn offline_account_has_mojang_uuid() {
        let account = Account::offline("Steve");
        assert_eq!(account.uuid.len(), 36);
        assert_eq!(account.kind, AccountKind::Offline);
        assert_eq!(account.launch().user_type, "legacy");
    }

    #[test]
    fn migrates_plaintext_tokens_to_keyring() {
        let dir = test_dir("migrate");
        let path = dir.join("accounts.json");
        std::fs::write(
            &path,
            serde_json::to_string_pretty(&vec![microsoft_account()]).unwrap(),
        )
        .unwrap();
        let secrets = MemorySecrets::default();
        let store = AccountStore::load_with_secrets(&path, Box::new(secrets.clone()));
        assert!(store.tokens_secure());
        let loaded = store.get("ms-1").unwrap();
        assert_eq!(loaded.access_token, "access-secret");
        assert_eq!(loaded.refresh_token.as_deref(), Some("refresh-secret"));

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("access-secret"));
        assert!(!text.contains("refresh-secret"));
        assert!(secrets
            .values
            .lock()
            .unwrap()
            .get("ms-1")
            .unwrap()
            .contains("refresh-secret"));

        let reloaded = AccountStore::load_with_secrets(&path, Box::new(secrets.clone()));
        assert_eq!(reloaded.get("ms-1").unwrap().access_token, "access-secret");
        assert!(!std::fs::read_to_string(&path)
            .unwrap()
            .contains("access-secret"));

        let mut reloaded = reloaded;
        reloaded.remove("ms-1").unwrap();
        assert!(secrets.values.lock().unwrap().get("ms-1").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn falls_back_to_plaintext_when_keyring_is_unavailable() {
        let dir = test_dir("fallback");
        let path = dir.join("accounts.json");
        std::fs::write(
            &path,
            serde_json::to_string_pretty(&vec![microsoft_account()]).unwrap(),
        )
        .unwrap();
        let store = AccountStore::load_with_secrets(&path, Box::new(FailingSecrets));
        assert!(!store.tokens_secure());
        assert_eq!(store.get("ms-1").unwrap().access_token, "access-secret");
        store.save().unwrap();
        assert!(!store.tokens_secure());
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("access-secret"));
        assert!(text.contains("refresh-secret"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn secret_chunks_cover_unicode_without_loss() {
        let secret = "Ж".repeat(2500) + "end";
        let chunks = chunk_secret(&secret);
        assert!(chunks
            .iter()
            .all(|chunk| chunk.chars().count() <= CHUNK_CHARS));
        assert_eq!(chunks.concat(), secret);
        assert_eq!(parse_meta("v1:abc123:3"), Some(("abc123".to_string(), 3)));
        assert_eq!(parse_meta("v1:123:0"), None);
        assert_eq!(parse_meta("broken"), None);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "uses real Windows Credential Manager"]
    fn windows_keyring_roundtrip_large_secret() {
        let store = OsSecrets;
        let id = format!("test-{}-{}", now_secs(), std::process::id());
        let secret = "A".repeat(4200) + "конец";
        store.set(&id, &secret).unwrap();
        assert_eq!(store.get(&id).unwrap().as_deref(), Some(secret.as_str()));
        store.delete(&id).unwrap();
        assert_eq!(store.get(&id).unwrap(), None);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "uses real Windows Credential Manager"]
    fn windows_migrates_and_restores_plaintext_account() {
        let dir = test_dir("windows-migrate");
        let path = dir.join("accounts.json");
        let mut account = microsoft_account();
        account.id = format!("ms-{}", now_secs());
        std::fs::write(
            &path,
            serde_json::to_string_pretty(&vec![account.clone()]).unwrap(),
        )
        .unwrap();

        let store = AccountStore::load(&path);
        let loaded = store.get(&account.id).unwrap();
        assert_eq!(loaded.access_token, "access-secret");
        assert_eq!(loaded.refresh_token.as_deref(), Some("refresh-secret"));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("access-secret"));
        assert!(!text.contains("refresh-secret"));

        let reloaded = AccountStore::load(&path);
        assert_eq!(
            reloaded.get(&account.id).unwrap().access_token,
            "access-secret"
        );

        let mut reloaded = reloaded;
        reloaded.remove(&account.id).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
