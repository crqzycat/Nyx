//! Thin client for the Modrinth API (v2). No API key needed, but a descriptive User-Agent is (see `http_client`).

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;

const API: &str = "https://api.modrinth.com/v2";

/// Project ids and slugs only contain letters, digits, `-` and `_`.
fn check_id(id: &str) -> Result<()> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        bail!("invalid Modrinth id: {id}");
    }
    Ok(())
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SearchHit {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub icon_url: Option<String>,
    pub author: String,
    pub downloads: u64,
}

#[derive(Deserialize)]
struct SearchResponse {
    hits: Vec<SearchHit>,
}

/// Searches mods that support the given Minecraft version and loader (e.g. `"fabric"`).
pub async fn search(
    client: &reqwest::Client,
    query: &str,
    mc_version: &str,
    loader: &str,
    offset: u32,
) -> Result<Vec<SearchHit>> {
    let facets = json!([
        ["project_type:mod"],
        [format!("versions:{mc_version}")],
        [format!("categories:{loader}")]
    ])
    .to_string();
    let resp: SearchResponse = client
        .get(format!("{API}/search"))
        .query(&[
            ("query", query.to_string()),
            ("facets", facets),
            ("limit", "20".to_string()),
            ("offset", offset.to_string()),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(resp.hits)
}

#[derive(Deserialize, Debug, Clone)]
pub struct Project {
    pub id: String,
    pub title: String,
    pub icon_url: Option<String>,
}

pub async fn project(client: &reqwest::Client, id: &str) -> Result<Project> {
    check_id(id)?;
    Ok(client
        .get(format!("{API}/project/{id}"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?)
}

#[derive(Deserialize, Debug, Clone)]
pub struct Version {
    pub id: String,
    pub project_id: String,
    pub version_number: String,
    /// `release`, `beta` or `alpha`
    pub version_type: String,
    pub files: Vec<VersionFile>,
    #[serde(default)]
    pub dependencies: Vec<Dependency>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct VersionFile {
    pub url: String,
    pub filename: String,
    pub primary: bool,
    pub hashes: Hashes,
}

#[derive(Deserialize, Debug, Clone)]
pub struct Hashes {
    pub sha1: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct Dependency {
    pub version_id: Option<String>,
    pub project_id: Option<String>,
    /// `required`, `optional`, `incompatible` or `embedded`
    pub dependency_type: String,
}

/// Versions of a project for one Minecraft version and loader, newest first.
pub async fn project_versions(
    client: &reqwest::Client,
    project_id: &str,
    mc_version: &str,
    loader: &str,
) -> Result<Vec<Version>> {
    check_id(project_id)?;
    Ok(client
        .get(format!("{API}/project/{project_id}/version"))
        .query(&[
            ("loaders", json!([loader]).to_string()),
            ("game_versions", json!([mc_version]).to_string()),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?)
}

pub async fn version(client: &reqwest::Client, id: &str) -> Result<Version> {
    check_id(id)?;
    Ok(client
        .get(format!("{API}/version/{id}"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?)
}

/// Newest release, or the newest version of any type if there is no release.
pub fn pick_version(versions: &[Version]) -> Option<&Version> {
    versions.iter().find(|v| v.version_type == "release").or(versions.first())
}
