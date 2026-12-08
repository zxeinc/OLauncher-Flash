//! Аккаунты: офлайн, Microsoft, Ely.by. Хранилище — `accounts.json`.

pub mod ely;
pub mod microsoft;

use crate::hashes::{now_secs, offline_uuid};
use crate::launch::LaunchAccount;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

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

/// Хранилище аккаунтов с атомарной записью.
pub struct AccountStore {
    path: PathBuf,
    accounts: Vec<Account>,
}

impl AccountStore {
    pub fn load(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let accounts = crate::files::read_json::<Vec<Account>>(&path).unwrap_or_default();
        Self { path, accounts }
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
        self.save()
    }

    pub fn save(&self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(&self.accounts)?;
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

    #[test]
    fn offline_account_has_mojang_uuid() {
        let account = Account::offline("Steve");
        assert_eq!(account.uuid.len(), 36);
        assert_eq!(account.kind, AccountKind::Offline);
        assert_eq!(account.launch().user_type, "legacy");
    }
}
