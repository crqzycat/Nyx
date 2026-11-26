//! Upload and removal of your own Nyx cape on the cape server.
//!
//! The server checks the login with Mojang: first the launcher joins a session with the Minecraft token
//! (`session/minecraft/join`), then it sends the name and that server id. The server asks Mojang
//! (`hasJoined`) who joined, so nobody can change the cape of an account they do not own.

use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::auth::Account;

/// Base address of the Nyx cape server.
pub const API_BASE: &str = "https://nyx-launcher.at/nyx";
/// Largest cape file the server accepts.
pub const MAX_BYTES: usize = 512 * 1024;

/// Checks the PNG header: a cape is 64x32, 128x64, 256x128 or 512x256 pixels. The server checks again.
pub fn check_png(png: &[u8]) -> Result<()> {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    if png.len() < 24 || !png.starts_with(SIGNATURE) || &png[12..16] != b"IHDR" {
        bail!("This is not a PNG image");
    }
    if png.len() > MAX_BYTES {
        bail!("The cape file is too large");
    }
    let w = u32::from_be_bytes(png[16..20].try_into()?);
    let h = u32::from_be_bytes(png[20..24].try_into()?);
    if ![64, 128, 256, 512].contains(&w) || h != w / 2 {
        bail!("A cape must be 64x32, 128x64, 256x128 or 512x256 pixels");
    }
    Ok(())
}

/// A new server id for one join. It is only used once, the server rejects a repeat.
fn new_server_id(name: &str) -> String {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let mut hasher = Sha256::new();
    hasher.update(name.as_bytes());
    hasher.update(nanos.to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    hex::encode(&hasher.finalize()[..16])
}

/// Tells Mojang that this account joins a session. Returns the server id used for it.
async fn join_session(client: &reqwest::Client, account: &Account) -> Result<String> {
    let server_id = new_server_id(&account.name);
    let body = serde_json::json!({
        "accessToken": account.mc_access_token,
        "selectedProfile": account.uuid.replace('-', ""),
        "serverId": server_id,
    });
    let res = client
        .post("https://sessionserver.mojang.com/session/minecraft/join")
        .json(&body)
        .send()
        .await
        .context("Mojang could not be reached")?;
    match res.status().as_u16() {
        204 => Ok(server_id),
        401 | 403 => bail!("Sign in again to upload your cape"),
        429 => bail!("Mojang is limiting requests right now. Try again in a minute."),
        code => bail!("Mojang answered with an error ({code})"),
    }
}

/// Uploads `png` as the cape of the account.
pub async fn upload(client: &reqwest::Client, account: &Account, png: &[u8]) -> Result<()> {
    check_png(png)?;
    let server_id = join_session(client, account).await?;
    let res = client
        .put(format!("{API_BASE}/cape"))
        .header("Content-Type", "image/png")
        .header("X-Nyx-Name", &account.name)
        .header("X-Nyx-Server-Id", &server_id)
        .body(png.to_vec())
        .send()
        .await
        .context("the cape server could not be reached")?;
    answer(res).await
}

/// Removes the cape of the account from the cape server.
pub async fn remove(client: &reqwest::Client, account: &Account) -> Result<()> {
    let server_id = join_session(client, account).await?;
    let res = client
        .delete(format!("{API_BASE}/cape"))
        .header("X-Nyx-Name", &account.name)
        .header("X-Nyx-Server-Id", &server_id)
        .send()
        .await
        .context("the cape server could not be reached")?;
    answer(res).await
}

/// Turns the answer of the cape server into a result. Shows the server's error text when there is one.
async fn answer(res: reqwest::Response) -> Result<()> {
    if res.status().is_success() {
        return Ok(());
    }
    let code = res.status().as_u16();
    let text = res.text().await.unwrap_or_default();
    let message = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| v["error"].as_str().map(str::to_string))
        .unwrap_or_else(|| format!("the cape server answered {code}"));
    bail!(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_header(w: u32, h: u32) -> Vec<u8> {
        let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
        v.extend_from_slice(&13u32.to_be_bytes());
        v.extend_from_slice(b"IHDR");
        v.extend_from_slice(&w.to_be_bytes());
        v.extend_from_slice(&h.to_be_bytes());
        v.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        v
    }

    #[test]
    fn accepts_cape_sizes() {
        assert!(check_png(&png_header(64, 32)).is_ok());
        assert!(check_png(&png_header(512, 256)).is_ok());
    }

    #[test]
    fn rejects_wrong_sizes_and_non_png() {
        assert!(check_png(&png_header(64, 64)).is_err());
        assert!(check_png(&png_header(1024, 512)).is_err());
        assert!(check_png(b"not a png, but long enough to pass the length check").is_err());
    }

    #[test]
    fn server_ids_are_hex_and_differ() {
        let a = new_server_id("Dev");
        let b = new_server_id("Dev");
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }
}
