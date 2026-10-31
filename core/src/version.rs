use std::collections::HashMap;

use serde::Deserialize;

use crate::download::{download_verified, DownloadTask};
use crate::manifest::VersionEntry;
use crate::paths::Dirs;
use crate::rules::Rule;

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct VersionJson {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub main_class: String,
    pub asset_index: AssetIndexRef,
    pub assets: String,
    pub downloads: Downloads,
    pub libraries: Vec<Library>,
    /// New format (1.13+).
    pub arguments: Option<Arguments>,
    /// Old format (< 1.13).
    pub minecraft_arguments: Option<String>,
    pub java_version: Option<JavaVersion>,
    /// Set for loader profiles (Fabric): the vanilla version they build on.
    pub inherits_from: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct JavaVersion {
    pub component: String,
    pub major_version: u32,
}

#[derive(Deserialize, Debug, Clone)]
pub struct AssetIndexRef {
    pub id: String,
    pub sha1: String,
    pub size: u64,
    pub url: String,
}

#[derive(Deserialize, Debug, Clone)]
pub struct Downloads {
    pub client: FileDownload,
}

#[derive(Deserialize, Debug, Clone)]
pub struct FileDownload {
    pub sha1: String,
    pub size: u64,
    pub url: String,
}

#[derive(Deserialize, Debug, Clone)]
pub struct Library {
    pub name: String,
    pub downloads: Option<LibraryDownloads>,
    pub rules: Option<Vec<Rule>>,
    /// Old-style natives: OS name -> classifier (may contain `${arch}`).
    pub natives: Option<HashMap<String, String>>,
    /// Maven base URL (Fabric/Quilt style libraries without `downloads`).
    pub url: Option<String>,
    pub sha1: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct LibraryDownloads {
    pub artifact: Option<Artifact>,
    pub classifiers: Option<HashMap<String, Artifact>>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct Artifact {
    pub path: String,
    /// Empty for files that the loader installer generates
    #[serde(default)]
    pub sha1: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub url: String,
}

#[derive(Deserialize, Debug, Clone, Default)]
pub struct Arguments {
    #[serde(default)]
    pub game: Vec<Argument>,
    #[serde(default)]
    pub jvm: Vec<Argument>,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(untagged)]
pub enum Argument {
    Plain(String),
    Conditional { rules: Vec<Rule>, value: OneOrMany },
}

#[derive(Deserialize, Debug, Clone)]
#[serde(untagged)]
pub enum OneOrMany {
    One(String),
    Many(Vec<String>),
}

/// Downloads (and caches, SHA1-verified) the version JSON, then parses it.
pub async fn load_version(
    client: &reqwest::Client,
    dirs: &Dirs,
    entry: &VersionEntry,
) -> anyhow::Result<VersionJson> {
    let path = dirs.version_json(&entry.id);
    download_verified(
        client,
        &DownloadTask {
            url: entry.url.clone(),
            dest: path.clone(),
            sha1: Some(entry.sha1.clone()),
        },
    )
    .await?;
    Ok(serde_json::from_slice(&tokio::fs::read(&path).await?)?)
}

impl VersionJson {
    /// Id of the version whose client jar is used (vanilla version for loader profiles).
    pub fn jar_id(&self) -> &str {
        self.inherits_from.as_deref().unwrap_or(&self.id)
    }
}

/// Loads a version by id. Uses the cached JSON when there is one, so no internet is needed
/// for a version that was downloaded before.
pub async fn load_version_by_id(
    client: &reqwest::Client,
    dirs: &Dirs,
    id: &str,
) -> anyhow::Result<VersionJson> {
    use anyhow::Context;
    if let Ok(bytes) = tokio::fs::read(dirs.version_json(id)).await {
        if let Ok(v) = serde_json::from_slice::<VersionJson>(&bytes) {
            return Ok(v);
        }
    }
    let manifest = crate::manifest::fetch_manifest_cached(client, dirs)
        .await
        .context("could not load the list of Minecraft versions")?;
    let entry = manifest
        .find(id)
        .with_context(|| format!("unknown Minecraft version {id}"))?;
    load_version(client, dirs, entry).await
}
