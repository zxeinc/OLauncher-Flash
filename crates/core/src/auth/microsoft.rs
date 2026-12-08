//! Вход Microsoft: device code → Xbox Live → XSTS → Minecraft.

use super::{Account, AccountKind};
use crate::hashes::now_secs;
use crate::http::Http;
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;
use tokio::time::Instant;

#[derive(Clone, Copy)]
pub struct OAuthEndpoints {
    pub device_url: &'static str,
    pub token_url: &'static str,
    pub scope: &'static str,
}

pub const MICROSOFT: OAuthEndpoints = OAuthEndpoints {
    device_url: "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode",
    token_url: "https://login.microsoftonline.com/consumers/oauth2/v2.0/token",
    scope: "XboxLive.signin offline_access",
};

const XBL_URL: &str = "https://user.auth.xboxlive.com/user/authenticate";
const XSTS_URL: &str = "https://xsts.auth.xboxlive.com/xsts/authorize";
const MC_LOGIN_URL: &str = "https://api.minecraftservices.com/authentication/login_with_xbox";
const MC_PROFILE_URL: &str = "https://api.minecraftservices.com/minecraft/profile";

#[derive(Clone, Debug)]
pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct TokenSet {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: u64,
}

pub enum TokenPoll {
    Pending,
    SlowDown,
    Ready(TokenSet),
}

/// Запрашивает код устройства. `on_code` вызывается до начала опроса, чтобы UI
/// успел показать код и открыть браузер.
pub async fn request_device_code(
    http: &Http,
    client_id: &str,
    endpoints: OAuthEndpoints,
) -> Result<DeviceCode> {
    if client_id.trim().is_empty() {
        bail!("не задан OAuth client id");
    }
    let mut form = HashMap::new();
    form.insert("client_id", client_id.to_string());
    form.insert("scope", endpoints.scope.to_string());
    let (status, body) = http.post_form_status(endpoints.device_url, &form).await?;
    let value: Value = serde_json::from_slice(&body).context("некорректный ответ device code")?;
    if status >= 400 || value.get("error").is_some() {
        bail!("не удалось получить код устройства: {}", describe(&value));
    }
    let text = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let device_code = text("device_code");
    let user_code = text("user_code");
    let verification_uri = text("verification_uri");
    if device_code.is_empty() || user_code.is_empty() || verification_uri.is_empty() {
        bail!("сервер авторизации вернул неполный код устройства");
    }
    Ok(DeviceCode {
        device_code,
        user_code,
        verification_uri,
        expires_in: value
            .get("expires_in")
            .and_then(Value::as_u64)
            .unwrap_or(900),
        interval: value.get("interval").and_then(Value::as_u64).unwrap_or(5),
        message: text("message"),
    })
}

/// Один шаг опроса токена. `Pending` — пользователь ещё не подтвердил вход.
pub async fn poll_token(
    http: &Http,
    client_id: &str,
    endpoints: OAuthEndpoints,
    device_code: &str,
) -> Result<TokenPoll> {
    let mut form = HashMap::new();
    form.insert("client_id", client_id.to_string());
    form.insert(
        "grant_type",
        "urn:ietf:params:oauth:grant-type:device_code".to_string(),
    );
    form.insert("device_code", device_code.to_string());
    let (status, body) = http.post_form_status(endpoints.token_url, &form).await?;
    let value: Value = serde_json::from_slice(&body).context("некорректный ответ токена")?;
    if let Some(error) = value.get("error").and_then(Value::as_str) {
        return match error {
            "authorization_pending" => Ok(TokenPoll::Pending),
            "slow_down" => Ok(TokenPoll::SlowDown),
            _ => bail!("вход отклонён: {}", describe(&value)),
        };
    }
    if status >= 400 {
        bail!("сервер авторизации ответил HTTP {status}");
    }
    let access_token = value
        .get("access_token")
        .and_then(Value::as_str)
        .context("в ответе нет access_token")?
        .to_string();
    Ok(TokenPoll::Ready(TokenSet {
        access_token,
        refresh_token: value
            .get("refresh_token")
            .and_then(Value::as_str)
            .map(str::to_string),
        expires_in: value
            .get("expires_in")
            .and_then(Value::as_u64)
            .unwrap_or(3600),
    }))
}

/// Опрашивает токен до успеха или истечения кода.
pub async fn wait_for_token(
    http: &Http,
    client_id: &str,
    endpoints: OAuthEndpoints,
    device: &DeviceCode,
) -> Result<TokenSet> {
    let deadline = Instant::now() + Duration::from_secs(device.expires_in.max(30));
    let mut interval = device.interval.max(1);
    loop {
        tokio::time::sleep(Duration::from_secs(interval)).await;
        if Instant::now() >= deadline {
            bail!("код устройства истёк, попробуйте снова");
        }
        match poll_token(http, client_id, endpoints, &device.device_code).await? {
            TokenPoll::Pending => {}
            TokenPoll::SlowDown => interval += 5,
            TokenPoll::Ready(tokens) => return Ok(tokens),
        }
    }
}

/// Полный вход Microsoft. `on_code` покажет код игроку.
pub async fn login<F>(http: &Http, client_id: &str, on_code: F) -> Result<Account>
where
    F: Fn(&DeviceCode) + Send + Sync,
{
    let device = request_device_code(http, client_id, MICROSOFT).await?;
    on_code(&device);
    let tokens = wait_for_token(http, client_id, MICROSOFT, &device).await?;
    finish_login(http, client_id, tokens).await
}

/// Обновление истёкшего токена по refresh_token.
pub async fn refresh(http: &Http, client_id: &str, refresh_token: &str) -> Result<Account> {
    let mut form = HashMap::new();
    form.insert("client_id", client_id.to_string());
    form.insert("grant_type", "refresh_token".to_string());
    form.insert("refresh_token", refresh_token.to_string());
    form.insert("scope", MICROSOFT.scope.to_string());
    let (status, body) = http.post_form_status(MICROSOFT.token_url, &form).await?;
    let value: Value = serde_json::from_slice(&body).context("некорректный ответ refresh")?;
    if status >= 400 || value.get("error").is_some() {
        bail!("не удалось обновить вход Microsoft: {}", describe(&value));
    }
    let tokens = TokenSet {
        access_token: value
            .get("access_token")
            .and_then(Value::as_str)
            .context("в ответе refresh нет access_token")?
            .to_string(),
        refresh_token: value
            .get("refresh_token")
            .and_then(Value::as_str)
            .map(str::to_string),
        expires_in: value
            .get("expires_in")
            .and_then(Value::as_u64)
            .unwrap_or(3600),
    };
    finish_login(http, client_id, tokens).await
}

async fn finish_login(http: &Http, client_id: &str, tokens: TokenSet) -> Result<Account> {
    let (uhs, xsts) = xbox_chain(http, &tokens.access_token).await?;

    let (status, body) = http
        .post_json_status(
            MC_LOGIN_URL,
            &json!({ "identityToken": format!("XBL3.0 x={uhs};{xsts}") }),
        )
        .await?;
    if status >= 400 {
        bail!(
            "Minecraft отклонил вход (HTTP {status}): {}",
            describe(&parse_json(&body))
        );
    }
    let login: Value = serde_json::from_slice(&body).context("некорректный ответ Minecraft")?;
    let access_token = login
        .get("access_token")
        .and_then(Value::as_str)
        .context("Minecraft не вернул токен")?
        .to_string();

    let (status, body) = http
        .get_with_status(MC_PROFILE_URL, Some(&access_token))
        .await?;
    if status == 404 {
        bail!("на этом аккаунте Microsoft нет Minecraft: Java Edition");
    }
    if status >= 400 {
        bail!("не удалось получить профиль Minecraft (HTTP {status})");
    }
    let profile: Value = serde_json::from_slice(&body).context("некорректный профиль Minecraft")?;
    let name = profile
        .get("name")
        .and_then(Value::as_str)
        .context("в профиле нет имени")?
        .to_string();
    let uuid = profile
        .get("id")
        .and_then(Value::as_str)
        .context("в профиле нет id")?
        .to_string();

    Ok(Account {
        id: uuid.clone(),
        name,
        kind: AccountKind::Microsoft,
        uuid,
        access_token,
        refresh_token: tokens.refresh_token,
        expires_at: Some(now_secs() + tokens.expires_in),
        client_id: Some(client_id.to_string()),
        skin: None,
    })
}

async fn xbox_chain(http: &Http, msa_token: &str) -> Result<(String, String)> {
    let xbl_body = json!({
        "Properties": {
            "AuthMethod": "RPS",
            "SiteName": "user.auth.xboxlive.com",
            "RpsTicket": format!("d={msa_token}")
        },
        "RelyingParty": "http://auth.xboxlive.com",
        "TokenType": "JWT"
    });
    let (status, body) = http.post_json_status(XBL_URL, &xbl_body).await?;
    if status >= 400 {
        bail!("Xbox Live отклонил вход (HTTP {status})");
    }
    let xbl: Value = serde_json::from_slice(&body).context("некорректный ответ Xbox Live")?;
    let xbl_token = xbl
        .get("Token")
        .and_then(Value::as_str)
        .context("Xbox Live не вернул токен")?
        .to_string();
    let uhs = xbl
        .pointer("/DisplayClaims/xui/0/uhs")
        .and_then(Value::as_str)
        .context("Xbox Live не вернул uhs")?
        .to_string();

    let xsts_body = json!({
        "Properties": {
            "SandboxId": "RETAIL",
            "UserTokens": [xbl_token]
        },
        "RelyingParty": "rp://api.minecraftservices.com/",
        "TokenType": "JWT"
    });
    let (status, body) = http.post_json_status(XSTS_URL, &xsts_body).await?;
    if status >= 400 {
        let value = parse_json(&body);
        let code = value.get("XErr").and_then(Value::as_i64).unwrap_or(0);
        bail!("{}", xsts_error(code));
    }
    let xsts: Value = serde_json::from_slice(&body).context("некорректный ответ XSTS")?;
    let xsts_token = xsts
        .get("Token")
        .and_then(Value::as_str)
        .context("XSTS не вернул токен")?
        .to_string();
    let uhs = xsts
        .pointer("/DisplayClaims/xui/0/uhs")
        .and_then(Value::as_str)
        .unwrap_or(&uhs)
        .to_string();
    Ok((uhs, xsts_token))
}

fn xsts_error(code: i64) -> String {
    match code {
        2148916233 => "у аккаунта Microsoft нет профиля Xbox Live".to_string(),
        2148916235 => "Xbox Live недоступен в регионе аккаунта".to_string(),
        2148916236 | 2148916237 => "аккаунту нужна проверка возраста".to_string(),
        2148916238 => "детский аккаунт: нужен доступ через семейную группу".to_string(),
        _ => format!("XSTS отклонил вход (XErr {code})"),
    }
}

fn parse_json(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap_or(Value::Null)
}

fn describe(value: &Value) -> String {
    value
        .get("error_description")
        .and_then(Value::as_str)
        .or_else(|| value.get("error").and_then(Value::as_str))
        .or_else(|| value.get("Message").and_then(Value::as_str))
        .unwrap_or("неизвестная ошибка")
        .to_string()
}
