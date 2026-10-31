//! Fabric and Quilt. Both publish ready-made loader profiles on a meta server,
//! which are merged into the vanilla version.

use std::collections::HashSet;

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::download::{download_verified, DownloadTask};
use crate::paths::Dirs;
use crate::profile::{merge, LoaderProfile};
use crate::version::VersionJson;

/// Where a meta server lives.
pub struct Meta {
    loader_url: &'static str,
    game_url: &'static str,
    id_prefix: &'static str,
}

pub const FABRIC: Meta = Meta {
    loader_url: "https://meta.fabricmc.net/v2/versions/loader",
    game_url: "https://meta.fabricmc.net/v2/versions/game",
    id_prefix: "fabric-loader",
};

pub const QUILT: Meta = Meta {
    loader_url: "https://meta.quiltmc.org/v3/versions/loader",
    game_url: "https://meta.quiltmc.org/v3/versions/game",
    id_prefix: "quilt-loader",
};

#[derive(Deserialize)]
struct LoaderEntry {
    loader: LoaderInfo,
}

#[derive(Deserialize)]
struct LoaderInfo {
    version: String,
    /// Fabric says it, Quilt does not (there pre-releases have a `-` in the version)
    #[serde(default)]
    stable: Option<bool>,
}

impl LoaderInfo {
    fn is_stable(&self) -> bool {
        self.stable.unwrap_or_else(|| !self.version.contains('-'))
    }
}

/// All loader versions for a Minecraft version, stable ones first (newest first).
pub async fn loader_versions(client: &reqwest::Client, meta: &Meta, mc: &str) -> Result<Vec<String>> {
    let list: Vec<LoaderEntry> = client
        .get(format!("{}/{mc}", meta.loader_url))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let (stable, other): (Vec<_>, Vec<_>) = list.into_iter().partition(|e| e.loader.is_stable());
    Ok(stable.into_iter().chain(other).map(|e| e.loader.version).collect())
}

/// Newest stable loader that supports the given Minecraft version.
pub async fn latest_loader(client: &reqwest::Client, meta: &Meta, mc: &str) -> Result<String> {
    loader_versions(client, meta, mc)
        .await?
        .into_iter()
        .next()
        .with_context(|| format!("no loader found for Minecraft {mc}"))
}

#[derive(Deserialize)]
struct GameEntry {
    version: String,
}

/// All Minecraft versions the loader supports.
pub async fn supported_game_versions(client: &reqwest::Client, meta: &Meta) -> Result<HashSet<String>> {
    let list: Vec<GameEntry> = client
        .get(meta.game_url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(list.into_iter().map(|g| g.version).collect())
}

/// Returns the vanilla version with the loader merged in.
/// Pass the result to `install_version` and `prepare_launch` like a normal version.
pub async fn load_version(
    client: &reqwest::Client,
    dirs: &Dirs,
    meta: &Meta,
    vanilla: &VersionJson,
    loader: &str,
) -> Result<VersionJson> {
    let mc = &vanilla.id;
    let id = format!("{}-{loader}-{mc}", meta.id_prefix);
    let dest = dirs.version_json(&id);
    download_verified(
        client,
        &DownloadTask {
            url: format!("{}/{mc}/{loader}/profile/json", meta.loader_url),
            dest: dest.clone(),
            sha1: None,
        },
    )
    .await?;
    let profile: LoaderProfile = serde_json::from_slice(&tokio::fs::read(&dest).await?)?;
    Ok(merge(vanilla.clone(), profile))
}
