//! Вход Ely.by: device code, затем профиль Minecraft через Ely API.

use super::microsoft::{request_device_code, wait_for_token, DeviceCode, OAuthEndpoints};
use super::{Account, AccountKind};
use crate::hashes::now_secs;
use crate::http::Http;
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::collections::HashMap;

pub const ELY: OAuthEndpoints = OAuthEndpoints {
    device_url: "https://account.ely.by/api/oauth2/v1/devicecode",
    token_url: "https://account.ely.by/api/oauth2/v1/token",
    scope: "account_info offline_access minecraft_server_session",
};

const PROFILE_URL: &str = "https://account.ely.by/api/mojang/services/minecraft/profile";

/// Полный вход Ely.by. `on_code` покажет код игроку.
pub async fn login<F>(http: &Http, client_id: &str, on_code: F) -> Result<Account>
where
    F: Fn(&DeviceCode) + Send + Sync,
{
    let device = request_device_code(http, client_id, ELY).await?;
    on_code(&device);
    let tokens = wait_for_token(http, client_id, ELY, &device).await?;
    profile_account(
        http,
        client_id,
        tokens.access_token,
        tokens.refresh_token,
        tokens.expires_in,
    )
    .await
}

/// Обновление токена Ely.by.
pub async fn refresh(http: &Http, client_id: &str, refresh_token: &str) -> Result<Account> {
    let mut form = HashMap::new();
    form.insert("client_id", client_id.to_string());
    form.insert("grant_type", "refresh_token".to_string());
    form.insert("refresh_token", refresh_token.to_string());
    let (status, body) = http.post_form_status(ELY.token_url, &form).await?;
    let value: Value = serde_json::from_slice(&body).context("некорректный ответ Ely.by")?;
    if status >= 400 || value.get("error").is_some() {
        bail!(
            "не удалось обновить вход Ely.by: {}",
            value
                .get("error_description")
                .and_then(Value::as_str)
                .or_else(|| value.get("error").and_then(Value::as_str))
                .unwrap_or("неизвестная ошибка")
        );
    }
    let access_token = value
        .get("access_token")
        .and_then(Value::as_str)
        .context("Ely.by не вернул токен")?
        .to_string();
    profile_account(
        http,
        client_id,
        access_token,
        value
            .get("refresh_token")
            .and_then(Value::as_str)
            .map(str::to_string),
        value
            .get("expires_in")
            .and_then(Value::as_u64)
            .unwrap_or(3600),
    )
    .await
}

async fn profile_account(
    http: &Http,
    client_id: &str,
    access_token: String,
    refresh_token: Option<String>,
    expires_in: u64,
) -> Result<Account> {
    let (status, body) = http
        .get_with_status(PROFILE_URL, Some(&access_token))
        .await?;
    if status >= 400 {
        bail!("Ely.by не отдал профиль Minecraft (HTTP {status})");
    }
    let profile: Value = serde_json::from_slice(&body).context("некорректный профиль Ely.by")?;
    let name = profile
        .get("name")
        .and_then(Value::as_str)
        .context("в профиле Ely.by нет имени")?
        .to_string();
    let uuid = profile
        .get("id")
        .and_then(Value::as_str)
        .context("в профиле Ely.by нет id")?
        .to_string();
    let skin = profile
        .get("skins")
        .and_then(|skins| {
            skins
                .get("SKIN")
                .or_else(|| skins.get("skin"))
                .or_else(|| skins.as_array().and_then(|list| list.first()))
        })
        .and_then(|skin| skin.get("url"))
        .and_then(Value::as_str)
        .map(str::to_string);

    Ok(Account {
        id: uuid.clone(),
        name,
        kind: AccountKind::Ely,
        uuid,
        access_token,
        refresh_token,
        expires_at: Some(now_secs() + expires_in),
        client_id: Some(client_id.to_string()),
        skin,
    })
}
