//! Mods of an instance: installing from Modrinth (with required dependencies), enabling, disabling, removing.
//!
//! Mods live in `<game dir>/mods`. Disabled mods get the extra suffix `.disabled`.
//! What Nyx installed is remembered in `<instance dir>/mods.json` (names, icons, which are dependencies).

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::download::{download_verified, DownloadTask};
use crate::instance::{Instance, Loader};
use crate::modrinth;
use crate::paths::Dirs;

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct InstalledMod {
    pub project_id: String,
    pub version_id: String,
    pub title: String,
    /// File name without `.disabled`
    pub filename: String,
    #[serde(default)]
    pub icon_url: Option<String>,
    /// Installed automatically because another mod needs it
    #[serde(default)]
    pub dependency: bool,
}

/// One jar in the mods folder. `title` and friends are only known for mods installed through Nyx.
#[derive(Serialize, Debug, Clone)]
pub struct ModEntry {
    /// Actual file name on disk (ends with `.disabled` if switched off)
    pub filename: String,
    pub enabled: bool,
    pub title: Option<String>,
    pub project_id: Option<String>,
    pub icon_url: Option<String>,
    pub dependency: bool,
}

fn mods_dir(dirs: &Dirs, inst: &Instance) -> PathBuf {
    inst.game_dir(dirs).join("mods")
}

fn records_path(dirs: &Dirs, inst: &Instance) -> PathBuf {
    dirs.instance_dir(&inst.id).join("mods.json")
}

/// File names come from the UI or the network, so they must never contain a path.
fn safe_name(name: &str) -> Result<()> {
    if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\']) {
        bail!("invalid file name: {name}");
    }
    Ok(())
}

async fn load_records(dirs: &Dirs, inst: &Instance) -> Result<Vec<InstalledMod>> {
    match tokio::fs::read(records_path(dirs, inst)).await {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.into()),
    }
}

async fn save_records(dirs: &Dirs, inst: &Instance, records: &[InstalledMod]) -> Result<()> {
    tokio::fs::write(records_path(dirs, inst), serde_json::to_vec_pretty(records)?).await?;
    Ok(())
}

pub async fn list_mods(dirs: &Dirs, inst: &Instance) -> Result<Vec<ModEntry>> {
    let records = load_records(dirs, inst).await?;
    let mut out = Vec::new();
    let mut entries = match tokio::fs::read_dir(mods_dir(dirs, inst)).await {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(e.into()),
    };
    while let Some(entry) = entries.next_entry().await? {
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        let (base, enabled) = match name.strip_suffix(".disabled") {
            Some(b) => (b.to_string(), false),
            None => (name.clone(), true),
        };
        if !base.ends_with(".jar") {
            continue;
        }
        let record = records.iter().find(|r| r.filename == base);
        out.push(ModEntry {
            filename: name,
            enabled,
            title: record.map(|r| r.title.clone()),
            project_id: record.map(|r| r.project_id.clone()),
            icon_url: record.and_then(|r| r.icon_url.clone()),
            dependency: record.is_some_and(|r| r.dependency),
        });
    }
    out.sort_by_key(|m| m.title.clone().unwrap_or_else(|| m.filename.clone()).to_lowercase());
    Ok(out)
}

/// Installs a mod and everything it requires. Returns what was newly installed
/// (empty if the mod was already there).
pub async fn install_mod(
    client: &reqwest::Client,
    dirs: &Dirs,
    inst: &Instance,
    project_id: &str,
) -> Result<Vec<InstalledMod>> {
    if inst.loader != Loader::Fabric {
        bail!("mods need a Fabric instance");
    }
    let dir = mods_dir(dirs, inst);
    tokio::fs::create_dir_all(&dir).await?;

    let mut records = load_records(dirs, inst).await?;
    let mut seen: HashSet<String> = records.iter().map(|r| r.project_id.clone()).collect();
    let mut added = Vec::new();
    let mut queue = VecDeque::from([(project_id.to_string(), false)]);

    while let Some((pid, is_dependency)) = queue.pop_front() {
        if !seen.insert(pid.clone()) {
            continue;
        }
        let info = modrinth::project(client, &pid).await?;
        let versions = modrinth::project_versions(client, &pid, &inst.mc_version, "fabric").await?;
        let Some(version) = modrinth::pick_version(&versions) else {
            bail!("{} has no Fabric version for Minecraft {}", info.title, inst.mc_version);
        };
        let file = version
            .files
            .iter()
            .find(|f| f.primary)
            .or(version.files.first())
            .with_context(|| format!("{} has no downloadable file", info.title))?;
        safe_name(&file.filename)?;

        download_verified(
            client,
            &DownloadTask {
                url: file.url.clone(),
                dest: dir.join(&file.filename),
                sha1: file.hashes.sha1.clone(),
            },
        )
        .await?;

        for dep in version.dependencies.iter().filter(|d| d.dependency_type == "required") {
            let dep_project = match (&dep.project_id, &dep.version_id) {
                (Some(p), _) => Some(p.clone()),
                (None, Some(v)) => Some(modrinth::version(client, v).await?.project_id),
                (None, None) => None,
            };
            if let Some(p) = dep_project {
                queue.push_back((p, true));
            }
        }

        let record = InstalledMod {
            project_id: pid,
            version_id: version.id.clone(),
            title: info.title,
            filename: file.filename.clone(),
            icon_url: info.icon_url,
            dependency: is_dependency,
        };
        records.push(record.clone());
        added.push(record);
    }

    save_records(dirs, inst, &records).await?;
    Ok(added)
}

pub async fn set_enabled(dirs: &Dirs, inst: &Instance, filename: &str, enabled: bool) -> Result<()> {
    safe_name(filename)?;
    let dir = mods_dir(dirs, inst);
    let base = filename.strip_suffix(".disabled").unwrap_or(filename);
    let from = dir.join(filename);
    let to = if enabled { dir.join(base) } else { dir.join(format!("{base}.disabled")) };
    if from != to {
        tokio::fs::rename(from, to).await?;
    }
    Ok(())
}

pub async fn remove_mod(dirs: &Dirs, inst: &Instance, filename: &str) -> Result<()> {
    safe_name(filename)?;
    tokio::fs::remove_file(mods_dir(dirs, inst).join(filename)).await?;
    let base = filename.strip_suffix(".disabled").unwrap_or(filename);
    let mut records = load_records(dirs, inst).await?;
    records.retain(|r| r.filename != base);
    save_records(dirs, inst, &records).await
}
