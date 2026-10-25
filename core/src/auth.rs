//! Microsoft login: device code flow -> Xbox Live -> XSTS -> Minecraft services.

use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;

const DEVICE_CODE_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode";
const TOKEN_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";
const SCOPE: &str = "XboxLive.signin offline_access";
const REFRESH_TOKEN_KEY: &str = "ms-refresh-token";

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// What the user has to do: open `verification_uri` and type `user_code`.
#[derive(Deserialize, Debug, Clone)]
pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    #[serde(default = "default_interval")]
    pub interval: u64,
}

fn default_interval() -> u64 {
    5
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

pub struct MsTokens {
    pub access_token: String,
    pub refresh_token: String,
}

/// A logged-in Minecraft account. Saved as JSON (refresh token inside, so treat the file as a secret).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Account {
    pub name: String,
    pub uuid: String,
    pub mc_access_token: String,
    /// Unix timestamp (seconds) when the Minecraft token expires.
    pub mc_expires_at: u64,
    pub ms_refresh_token: String,
}

impl Account {
    pub fn token_valid(&self) -> bool {
        now_secs() + 60 < self.mc_expires_at
    }

    pub async fn load(path: &Path) -> Result<Option<Account>> {
        match tokio::fs::read(path).await {
            Ok(bytes) => {
                let mut account: Account = serde_json::from_slice(&bytes)?;
                if account.ms_refresh_token.is_empty() {
                    // the refresh token lives in the credential store
                    match crate::secret_store::get(REFRESH_TOKEN_KEY) {
                        Some(token) => account.ms_refresh_token = token,
                        None => return Ok(None),
                    }
                }
                Ok(Some(account))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub async fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        // The refresh token is the one long-lived secret: keep it out of the file if we can
        let mut to_write = self.clone();
        if crate::secret_store::set(REFRESH_TOKEN_KEY, &self.ms_refresh_token).is_ok() {
            to_write.ms_refresh_token = String::new();
        }
        tokio::fs::write(path, serde_json::to_vec_pretty(&to_write)?).await?;
        Ok(())
    }
}

pub async fn request_device_code(client: &reqwest::Client, client_id: &str) -> Result<DeviceCode> {
    let resp = client
        .post(DEVICE_CODE_URL)
        .form(&[("client_id", client_id), ("scope", SCOPE)])
        .send()
        .await?;
    if !resp.status().is_success() {
        let body = resp.text().await.unwrap_or_default();
        bail!("device code request failed: {body}");
    }
    Ok(resp.json().await?)
}

/// Waits until the user finished the login in the browser.
pub async fn poll_device_code(
    client: &reqwest::Client,
    client_id: &str,
    dc: &DeviceCode,
) -> Result<MsTokens> {
    let mut interval = dc.interval.max(1);
    let deadline = Instant::now() + Duration::from_secs(dc.expires_in);
    loop {
        tokio::time::sleep(Duration::from_secs(interval)).await;
        if Instant::now() > deadline {
            bail!("the login code expired");
        }
        let tr: TokenResponse = client
            .post(TOKEN_URL)
            .form(&[
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("client_id", client_id),
                ("device_code", dc.device_code.as_str()),
            ])
            .send()
            .await?
            .json()
            .await?;
        match (tr.access_token, tr.error.as_deref()) {
            (Some(access_token), _) => {
                return Ok(MsTokens {
                    access_token,
                    refresh_token: tr.refresh_token.context("no refresh token in response")?,
                })
            }
            (None, Some("authorization_pending")) => {}
            (None, Some("slow_down")) => interval += 5,
            (None, Some(e)) => bail!("login failed: {e}: {}", tr.error_description.unwrap_or_default()),
            (None, None) => bail!("unexpected response from Microsoft"),
        }
    }
}

pub async fn refresh_ms(
    client: &reqwest::Client,
    client_id: &str,
    refresh_token: &str,
) -> Result<MsTokens> {
    let tr: TokenResponse = client
        .post(TOKEN_URL)
        .form(&[
            ("grant_type", "refresh_token"),
            ("client_id", client_id),
            ("refresh_token", refresh_token),
            ("scope", SCOPE),
        ])
        .send()
        .await?
        .json()
        .await?;
    let Some(access_token) = tr.access_token else {
        bail!("refresh failed: {}", tr.error_description.or(tr.error).unwrap_or_default());
    };
    Ok(MsTokens {
        access_token,
        refresh_token: tr.refresh_token.unwrap_or_else(|| refresh_token.to_string()),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct XboxResponse {
    token: String,
    display_claims: DisplayClaims,
}

#[derive(Deserialize)]
struct DisplayClaims {
    xui: Vec<Xui>,
}

#[derive(Deserialize)]
struct Xui {
    uhs: String,
}

async fn xbox_live(client: &reqwest::Client, ms_access_token: &str) -> Result<XboxResponse> {
    let resp = client
        .post("https://user.auth.xboxlive.com/user/authenticate")
        .header("Accept", "application/json")
        .json(&json!({
            "Properties": {
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": format!("d={ms_access_token}")
            },
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT"
        }))
        .send()
        .await?
        .error_for_status()?;
    Ok(resp.json().await?)
}

fn xsts_error(code: Option<u64>) -> String {
    match code {
        Some(2148916233) => "This Microsoft account has no Xbox account. Create one first.".into(),
        Some(2148916235) => "Xbox Live is not available in your country.".into(),
        Some(2148916236) | Some(2148916237) => "The account needs adult verification on Xbox.".into(),
        Some(2148916238) => "Child account: an adult has to add it to a Microsoft family.".into(),
        Some(other) => format!("Xbox error {other}"),
        None => "Xbox authorization failed".into(),
    }
}

async fn xsts(client: &reqwest::Client, xbl_token: &str) -> Result<XboxResponse> {
    let resp = client
        .post("https://xsts.auth.xboxlive.com/xsts/authorize")
        .header("Accept", "application/json")
        .json(&json!({
            "Properties": { "SandboxId": "RETAIL", "UserTokens": [xbl_token] },
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT"
        }))
        .send()
        .await?;
    if !resp.status().is_success() {
        let body: serde_json::Value = resp.json().await.unwrap_or_default();
        bail!("{}", xsts_error(body["XErr"].as_u64()));
    }
    Ok(resp.json().await?)
}

#[derive(Deserialize)]
struct McLogin {
    access_token: String,
    expires_in: u64,
}

#[derive(Deserialize)]
struct McProfile {
    id: String,
    name: String,
}

async fn minecraft_login(client: &reqwest::Client, uhs: &str, xsts_token: &str) -> Result<McLogin> {
    let resp = client
        .post("https://api.minecraftservices.com/authentication/login_with_xbox")
        .json(&json!({ "identityToken": format!("XBL3.0 x={uhs};{xsts_token}") }))
        .send()
        .await?;
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if body.contains("Invalid app registration") {
            bail!("Mojang has not approved this Azure client ID yet (see https://aka.ms/AppRegInfo)");
        }
        bail!("Minecraft login failed ({status}): {body}");
    }
    Ok(resp.json().await?)
}

async fn minecraft_profile(client: &reqwest::Client, mc_token: &str) -> Result<McProfile> {
    let resp = client
        .get("https://api.minecraftservices.com/minecraft/profile")
        .bearer_auth(mc_token)
        .send()
        .await?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        bail!("This account does not own Minecraft: Java Edition");
    }
    Ok(resp.error_for_status()?.json().await?)
}

async fn account_from_ms(client: &reqwest::Client, ms: MsTokens) -> Result<Account> {
    let xbl = xbox_live(client, &ms.access_token).await?;
    let xs = xsts(client, &xbl.token).await?;
    let uhs = xs.display_claims.xui.first().context("no user hash from XSTS")?.uhs.clone();
    let mc = minecraft_login(client, &uhs, &xs.token).await?;
    let profile = minecraft_profile(client, &mc.access_token).await?;
    Ok(Account {
        name: profile.name,
        uuid: profile.id,
        mc_access_token: mc.access_token,
        mc_expires_at: now_secs() + mc.expires_in,
        ms_refresh_token: ms.refresh_token,
    })
}

/// Full interactive login. `on_code` is where you show the code and URL to the user.
pub async fn login_with_device_code(
    client: &reqwest::Client,
    client_id: &str,
    on_code: impl FnOnce(&DeviceCode),
) -> Result<Account> {
    let dc = request_device_code(client, client_id).await?;
    on_code(&dc);
    let ms = poll_device_code(client, client_id, &dc).await?;
    account_from_ms(client, ms).await
}

/// Gets a fresh Minecraft token with the saved refresh token, no user interaction.
pub async fn refresh_account(
    client: &reqwest::Client,
    client_id: &str,
    account: &Account,
) -> Result<Account> {
    let ms = refresh_ms(client, client_id, &account.ms_refresh_token).await?;
    account_from_ms(client, ms).await
}

/// Loads the saved account, refreshes it if the token ran out, or starts a new login.
/// The result is saved to `path`.
pub async fn ensure_account(
    client: &reqwest::Client,
    client_id: &str,
    path: &Path,
    on_code: impl FnOnce(&DeviceCode),
) -> Result<Account> {
    let refreshed = match Account::load(path).await? {
        Some(acc) if acc.token_valid() => return Ok(acc),
        Some(acc) => refresh_account(client, client_id, &acc).await.ok(),
        None => None,
    };
    let account = match refreshed {
        Some(acc) => acc,
        None => login_with_device_code(client, client_id, on_code).await?,
    };
    account.save(path).await?;
    Ok(account)
}
