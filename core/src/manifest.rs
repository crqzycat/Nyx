use serde::Deserialize;

const MANIFEST_URL: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

#[derive(Deserialize, Debug, Clone)]
pub struct VersionManifest {
    pub latest: Latest,
    pub versions: Vec<VersionEntry>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct Latest {
    pub release: String,
    pub snapshot: String,
}

#[derive(Deserialize, Debug, Clone)]
pub struct VersionEntry {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    pub sha1: String,
}

/// Like `fetch_manifest`, but remembers the list on disk and falls back to it when offline.
pub async fn fetch_manifest_cached(
    client: &reqwest::Client,
    dirs: &crate::paths::Dirs,
) -> anyhow::Result<VersionManifest> {
    let cache = dirs.root.join("version_manifest.json");
    let online: anyhow::Result<String> = async {
        Ok(client.get(MANIFEST_URL).send().await?.error_for_status()?.text().await?)
    }
    .await;
    match online {
        Ok(text) => {
            let manifest: VersionManifest = serde_json::from_str(&text)?;
            let _ = tokio::fs::create_dir_all(&dirs.root).await;
            let _ = tokio::fs::write(&cache, text).await;
            Ok(manifest)
        }
        Err(e) => match tokio::fs::read(&cache).await {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(_) => Err(e),
        },
    }
}

pub async fn fetch_manifest(client: &reqwest::Client) -> anyhow::Result<VersionManifest> {
    Ok(client
        .get(MANIFEST_URL)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?)
}

impl VersionManifest {
    pub fn find(&self, id: &str) -> Option<&VersionEntry> {
        self.versions.iter().find(|v| v.id == id)
    }
}
