//! Skins of Microsoft accounts (the face is cut out in the UI). Cached for a day on disk.

use std::time::Duration;

use anyhow::{bail, Context, Result};
use base64::Engine;

use crate::paths::Dirs;

const MAX_AGE: Duration = Duration::from_secs(24 * 3600);

async fn fetch(client: &reqwest::Client, uuid: &str) -> Result<Vec<u8>> {
    let profile: serde_json::Value = client
        .get(format!("https://sessionserver.mojang.com/session/minecraft/profile/{uuid}"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let value = profile["properties"]
        .as_array()
        .and_then(|props| props.iter().find(|p| p["name"] == "textures"))
        .and_then(|p| p["value"].as_str())
        .context("the profile has no skin data")?;
    let decoded = base64::engine::general_purpose::STANDARD.decode(value)?;
    let textures: serde_json::Value = serde_json::from_slice(&decoded)?;
    let url = textures["textures"]["SKIN"]["url"]
        .as_str()
        .context("this account uses a default skin")?;
    if !url.starts_with("http://textures.minecraft.net/") && !url.starts_with("https://textures.minecraft.net/") {
        bail!("unexpected skin address");
    }
    let url = url.replacen("http://", "https://", 1);
    Ok(client.get(url).send().await?.error_for_status()?.bytes().await?.to_vec())
}

/// The skin image (PNG) of a Minecraft account. Falls back to an older copy when offline.
pub async fn skin_png(client: &reqwest::Client, dirs: &Dirs, uuid: &str) -> Result<Vec<u8>> {
    let uuid = uuid.replace('-', "");
    if uuid.is_empty() || !uuid.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("invalid account id");
    }
    let cache = dirs.root.join("skins").join(format!("{uuid}.png"));
    let fresh = tokio::fs::metadata(&cache)
        .await
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < MAX_AGE);
    if fresh {
        if let Ok(bytes) = tokio::fs::read(&cache).await {
            return Ok(bytes);
        }
    }
    match fetch(client, &uuid).await {
        Ok(bytes) => {
            if let Some(parent) = cache.parent() {
                let _ = tokio::fs::create_dir_all(parent).await;
            }
            let _ = tokio::fs::write(&cache, &bytes).await;
            Ok(bytes)
        }
        Err(e) => match tokio::fs::read(&cache).await {
            Ok(bytes) => Ok(bytes),
            Err(_) => Err(e),
        },
    }
}
