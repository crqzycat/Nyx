//! Fabric support: loads the loader profile from Fabric's meta API and merges it into the vanilla version.

use std::collections::HashSet;

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::download::{download_verified, DownloadTask};
use crate::paths::Dirs;
use crate::version::{Arguments, Library, VersionJson};

const META: &str = "https://meta.fabricmc.net/v2/versions/loader";

#[derive(Deserialize)]
struct LoaderEntry {
    loader: LoaderInfo,
}

#[derive(Deserialize)]
struct LoaderInfo {
    version: String,
    stable: bool,
}

/// Newest stable Fabric loader that supports the given Minecraft version.
pub async fn latest_loader(client: &reqwest::Client, mc: &str) -> Result<String> {
    let list: Vec<LoaderEntry> = client
        .get(format!("{META}/{mc}"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    list.iter()
        .find(|e| e.loader.stable)
        .or(list.first())
        .map(|e| e.loader.version.clone())
        .with_context(|| format!("Fabric does not support Minecraft {mc}"))
}

/// All Fabric loader versions for a Minecraft version, stable ones first (newest first).
pub async fn loader_versions(client: &reqwest::Client, mc: &str) -> Result<Vec<String>> {
    let list: Vec<LoaderEntry> = client
        .get(format!("{META}/{mc}"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let (stable, other): (Vec<_>, Vec<_>) = list.into_iter().partition(|e| e.loader.stable);
    Ok(stable.into_iter().chain(other).map(|e| e.loader.version).collect())
}

#[derive(Deserialize)]
struct GameEntry {
    version: String,
}

/// All Minecraft versions Fabric supports (Fabric starts at 1.14, there is nothing older).
pub async fn supported_game_versions(client: &reqwest::Client) -> Result<HashSet<String>> {
    let list: Vec<GameEntry> = client
        .get("https://meta.fabricmc.net/v2/versions/game")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(list.into_iter().map(|g| g.version).collect())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Profile {
    id: String,
    #[serde(rename = "type")]
    kind: Option<String>,
    main_class: String,
    arguments: Option<Arguments>,
    #[serde(default)]
    libraries: Vec<Library>,
}

/// Returns the vanilla version with the Fabric loader merged in.
/// Pass the result to `install_version` and `prepare_launch` like a normal version.
pub async fn load_fabric_version(
    client: &reqwest::Client,
    dirs: &Dirs,
    vanilla: &VersionJson,
    loader: &str,
) -> Result<VersionJson> {
    let mc = &vanilla.id;
    let id = format!("fabric-loader-{loader}-{mc}");
    let dest = dirs.version_json(&id);
    download_verified(
        client,
        &DownloadTask {
            url: format!("{META}/{mc}/{loader}/profile/json"),
            dest: dest.clone(),
            sha1: None,
        },
    )
    .await?;
    let profile: Profile = serde_json::from_slice(&tokio::fs::read(&dest).await?)?;
    Ok(merge(vanilla.clone(), profile))
}

fn merge(mut v: VersionJson, p: Profile) -> VersionJson {
    v.inherits_from = Some(v.id.clone());
    v.id = p.id;
    if let Some(kind) = p.kind {
        v.kind = kind;
    }
    v.main_class = p.main_class;

    // Loader libraries first, then the vanilla ones
    let mut libs = p.libraries;
    libs.extend(std::mem::take(&mut v.libraries));
    v.libraries = libs;

    if let Some(extra) = p.arguments {
        let mut args = v.arguments.take().unwrap_or_default();
        args.game.extend(extra.game);
        args.jvm.extend(extra.jvm);
        v.arguments = Some(args);
    }
    v
}
