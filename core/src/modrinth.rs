//! Thin client for the Modrinth API (v2). No API key needed, but a descriptive User-Agent is (see `http_client`).

use std::collections::HashMap;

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
    #[serde(default)]
    total_hits: u64,
}

/// One page of search results and how many results there are in total.
#[derive(Serialize, Debug, Clone)]
pub struct SearchPage {
    pub hits: Vec<SearchHit>,
    pub total_hits: u64,
}

/// Searches projects of one type (`mod`, `resourcepack`, `shader`, `datapack`, `modpack`).
/// `mc_version` and `loaders` narrow the results when given (any of the loaders matches).
pub async fn search(
    client: &reqwest::Client,
    query: &str,
    project_type: &str,
    mc_version: Option<&str>,
    loaders: Option<&[&str]>,
    offset: u32,
) -> Result<Vec<SearchHit>> {
    Ok(search_page(client, query, project_type, mc_version, loaders, None, offset).await?.hits)
}

/// Like `search`, with the total number of results and a sort order
/// (`relevance`, `downloads`, `follows`, `newest` or `updated`).
pub async fn search_page(
    client: &reqwest::Client,
    query: &str,
    project_type: &str,
    mc_version: Option<&str>,
    loaders: Option<&[&str]>,
    sort: Option<&str>,
    offset: u32,
) -> Result<SearchPage> {
    let sort = match sort {
        Some(s @ ("relevance" | "downloads" | "follows" | "newest" | "updated")) => s,
        _ => "relevance",
    };
    let mut facets = vec![json!([format!("project_type:{project_type}")])];
    if let Some(v) = mc_version {
        facets.push(json!([format!("versions:{v}")]));
    }
    if let Some(list) = loaders {
        // one group = any of them
        let any: Vec<String> = list.iter().map(|l| format!("categories:{l}")).collect();
        facets.push(json!(any));
    }
    let resp: SearchResponse = client
        .get(format!("{API}/search"))
        .query(&[
            ("query", query.to_string()),
            ("facets", serde_json::Value::Array(facets).to_string()),
            ("index", sort.to_string()),
            ("limit", "20".to_string()),
            ("offset", offset.to_string()),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(SearchPage { hits: resp.hits, total_hits: resp.total_hits })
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

/// Several projects at once (in chunks, the ids go into the URL).
pub async fn projects(client: &reqwest::Client, ids: &[String]) -> Result<Vec<Project>> {
    let mut out = Vec::new();
    for chunk in ids.chunks(50) {
        for id in chunk {
            check_id(id)?;
        }
        let mut part: Vec<Project> = client
            .get(format!("{API}/projects"))
            .query(&[("ids", json!(chunk).to_string())])
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        out.append(&mut part);
    }
    Ok(out)
}

#[derive(Deserialize, Debug, Clone)]
pub struct Version {
    pub id: String,
    pub project_id: String,
    pub version_number: String,
    /// `release`, `beta` or `alpha`
    pub version_type: String,
    #[serde(default)]
    pub date_published: String,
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

/// Versions of a project, newest first, optionally for one Minecraft version and certain loaders.
pub async fn project_versions(
    client: &reqwest::Client,
    project_id: &str,
    mc_version: Option<&str>,
    loaders: Option<&[&str]>,
) -> Result<Vec<Version>> {
    check_id(project_id)?;
    let mut query: Vec<(&str, String)> = Vec::new();
    if let Some(l) = loaders {
        query.push(("loaders", json!(l).to_string()));
    }
    if let Some(v) = mc_version {
        query.push(("game_versions", json!([v]).to_string()));
    }
    Ok(client
        .get(format!("{API}/project/{project_id}/version"))
        .query(&query)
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

/// Finds the Modrinth version for each file hash (SHA1). Unknown files are missing from the result.
pub async fn versions_by_hash(
    client: &reqwest::Client,
    hashes: &[String],
) -> Result<HashMap<String, Version>> {
    if hashes.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(client
        .post(format!("{API}/version_files"))
        .json(&json!({ "hashes": hashes, "algorithm": "sha1" }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?)
}

/// For each file hash the newest compatible version of the same project.
pub async fn latest_by_hash(
    client: &reqwest::Client,
    hashes: &[String],
    loaders: Option<&[&str]>,
    mc_version: &str,
) -> Result<HashMap<String, Version>> {
    if hashes.is_empty() {
        return Ok(HashMap::new());
    }
    let mut body = json!({ "hashes": hashes, "algorithm": "sha1", "game_versions": [mc_version] });
    if let Some(l) = loaders {
        body["loaders"] = json!(l);
    }
    Ok(client
        .post(format!("{API}/version_files/update"))
        .json(&body)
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
