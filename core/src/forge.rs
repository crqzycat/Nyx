//! Forge and NeoForge. They have no ready-made profile: the official installer is run (headless) and
//! it downloads the libraries and patches the game. Afterwards the version JSON it wrote is merged
//! into the vanilla version like the other loaders.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;

use anyhow::{bail, Context, Result};
use serde::Deserialize;

use crate::download::{download_verified, DownloadTask};
use crate::paths::Dirs;
use crate::profile::{merge, LoaderProfile};
use crate::version::VersionJson;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavor {
    Forge,
    NeoForge,
}

impl Flavor {
    fn name(self) -> &'static str {
        match self {
            Flavor::Forge => "Forge",
            Flavor::NeoForge => "NeoForge",
        }
    }
}

const FORGE_METADATA: &str = "https://files.minecraftforge.net/net/minecraftforge/forge/maven-metadata.json";
const FORGE_PROMOS: &str = "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json";
const NEOFORGE_VERSIONS: &str = "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge";

/// Minecraft version -> entries like `1.20.1-47.2.0`, oldest first
async fn forge_metadata(client: &reqwest::Client) -> Result<HashMap<String, Vec<String>>> {
    Ok(client.get(FORGE_METADATA).send().await?.error_for_status()?.json().await?)
}

#[derive(Deserialize)]
struct Promos {
    promos: HashMap<String, String>,
}

#[derive(Deserialize)]
struct NeoList {
    versions: Vec<String>,
}

/// All NeoForge versions, oldest first
async fn neoforge_versions(client: &reqwest::Client) -> Result<Vec<String>> {
    let list: NeoList = client.get(NEOFORGE_VERSIONS).send().await?.error_for_status()?.json().await?;
    Ok(list.versions)
}

/// NeoForge `21.1.172` belongs to Minecraft 1.21.1, `20.4.x` to 1.20.4. With the new Minecraft
/// numbering (26.x) the versions start with the Minecraft version itself.
fn neoforge_prefix(mc: &str) -> String {
    match mc.strip_prefix("1.") {
        Some(rest) => {
            let mut parts = rest.split('.');
            let major = parts.next().unwrap_or("0");
            let minor = parts.next().unwrap_or("0");
            format!("{major}.{minor}.")
        }
        None => format!("{mc}."),
    }
}

fn neoforge_mc(version: &str) -> Option<String> {
    let mut parts = version.split('.');
    let a: u32 = parts.next()?.parse().ok()?;
    let b = parts.next()?;
    Some(if a >= 26 {
        format!("{a}.{b}")
    } else if b == "0" {
        format!("1.{a}")
    } else {
        format!("1.{a}.{b}")
    })
}

/// All Minecraft versions that have this loader.
pub async fn game_versions(client: &reqwest::Client, flavor: Flavor) -> Result<HashSet<String>> {
    Ok(match flavor {
        Flavor::Forge => forge_metadata(client).await?.into_keys().collect(),
        Flavor::NeoForge => neoforge_versions(client)
            .await?
            .iter()
            .filter_map(|v| neoforge_mc(v))
            .collect(),
    })
}

/// Loader versions for a Minecraft version (without the Minecraft part), newest first, stable ones first.
pub async fn versions_for(client: &reqwest::Client, flavor: Flavor, mc: &str) -> Result<Vec<String>> {
    let mut list: Vec<String> = match flavor {
        Flavor::Forge => {
            let prefix = format!("{mc}-");
            forge_metadata(client)
                .await?
                .get(mc)
                .map(|entries| entries.iter().filter_map(|e| e.strip_prefix(&prefix).map(str::to_string)).collect())
                .unwrap_or_default()
        }
        Flavor::NeoForge => {
            let prefix = neoforge_prefix(mc);
            neoforge_versions(client).await?.into_iter().filter(|v| v.starts_with(&prefix)).collect()
        }
    };
    list.reverse();
    let (stable, other): (Vec<_>, Vec<_>) = list.into_iter().partition(|v| !v.contains('-') || flavor == Flavor::Forge);
    Ok(stable.into_iter().chain(other).collect())
}

/// Forge: the "recommended" version if there is one, otherwise the newest. NeoForge: the newest stable one.
pub async fn latest(client: &reqwest::Client, flavor: Flavor, mc: &str) -> Result<String> {
    let list = versions_for(client, flavor, mc).await?;
    if flavor == Flavor::Forge {
        if let Ok(resp) = client.get(FORGE_PROMOS).send().await {
            if let Ok(promos) = resp.json::<Promos>().await {
                for key in [format!("{mc}-recommended"), format!("{mc}-latest")] {
                    if let Some(v) = promos.promos.get(&key) {
                        let suffixed = format!("{v}-");
                        if let Some(found) = list.iter().find(|e| *e == v || e.starts_with(&suffixed)) {
                            return Ok(found.clone());
                        }
                    }
                }
            }
        }
    }
    list.into_iter()
        .next()
        .with_context(|| format!("{} does not support Minecraft {mc}", flavor.name()))
}

/// The id the installer gives its version (`version.json`, or `versionInfo` in very old installers).
fn read_profile_id(installer: &Path) -> Result<String> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(installer)?)?;
    if let Ok(mut file) = zip.by_name("version.json") {
        let mut text = String::new();
        file.read_to_string(&mut text)?;
        let json: serde_json::Value = serde_json::from_str(&text)?;
        if let Some(id) = json["id"].as_str() {
            return Ok(id.to_string());
        }
    }
    let mut file = zip
        .by_name("install_profile.json")
        .context("this installer has no version information")?;
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    let json: serde_json::Value = serde_json::from_str(&text)?;
    json["versionInfo"]["id"]
        .as_str()
        .map(str::to_string)
        .context("could not read the version id from the installer")
}

async fn run_installer(java: &Path, installer: &Path, root: &Path, flavor: Flavor) -> Result<()> {
    let flag = match flavor {
        Flavor::Forge => "--installClient",
        Flavor::NeoForge => "--install-client",
    };
    let mut cmd = tokio::process::Command::new(java);
    cmd.arg("-jar").arg(installer).arg(flag).arg(root).current_dir(root);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // no console window
    let out = cmd.output().await.context("could not start the installer")?;
    if !out.status.success() {
        let text = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        let mut tail: Vec<&str> = text.lines().rev().filter(|l| !l.trim().is_empty()).take(12).collect();
        tail.reverse();
        bail!("The {} installer failed:\n{}", flavor.name(), tail.join("\n"));
    }
    Ok(())
}

/// Installs the loader (once) and returns the vanilla version with it merged in.
/// The vanilla files of `vanilla` (client jar and version JSON) must already be in place.
/// `on_install` is called right before the (slow) installer runs.
pub async fn load(
    client: &reqwest::Client,
    dirs: &Dirs,
    flavor: Flavor,
    vanilla: &VersionJson,
    version: &str,
    java: &Path,
    on_install: impl FnOnce(),
) -> Result<VersionJson> {
    let mc = &vanilla.id;
    let (url, file) = match flavor {
        Flavor::Forge => {
            let entry = format!("{mc}-{version}");
            (
                format!("https://maven.minecraftforge.net/net/minecraftforge/forge/{entry}/forge-{entry}-installer.jar"),
                format!("forge-{entry}-installer.jar"),
            )
        }
        Flavor::NeoForge => (
            format!("https://maven.neoforged.net/releases/net/neoforged/neoforge/{version}/neoforge-{version}-installer.jar"),
            format!("neoforge-{version}-installer.jar"),
        ),
    };
    let installer = dirs.root.join("installers").join(file);
    download_verified(client, &DownloadTask { url, dest: installer.clone(), sha1: None }).await?;

    let profile_id = {
        let installer = installer.clone();
        tokio::task::spawn_blocking(move || read_profile_id(&installer)).await??
    };
    if profile_id.is_empty() || profile_id.starts_with('.') || profile_id.contains(['/', '\\']) {
        bail!("unexpected version id from the installer: {profile_id}");
    }

    let json_path = dirs.version_json(&profile_id);
    let marker = json_path.with_file_name(".nyx-installed");
    if !(tokio::fs::try_exists(&json_path).await? && tokio::fs::try_exists(&marker).await?) {
        // The installer insists on a launcher_profiles.json
        let profiles = dirs.root.join("launcher_profiles.json");
        if !tokio::fs::try_exists(&profiles).await? {
            tokio::fs::write(&profiles, br#"{"profiles":{},"version":3}"#).await?;
        }
        on_install();
        run_installer(java, &installer, &dirs.root, flavor).await?;
        tokio::fs::write(&marker, b"ok").await?;
    }

    let bytes = tokio::fs::read(&json_path)
        .await
        .with_context(|| format!("the installer did not create {}", json_path.display()))?;
    let profile: LoaderProfile = serde_json::from_slice(&bytes)?;
    Ok(merge(vanilla.clone(), profile))
}
