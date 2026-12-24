//! Content of an instance: mods, resource packs, shaders and datapacks from Modrinth.
//! Installing (mods with their required dependencies), updating, switching versions,
//! enabling, disabling and removing.
//!
//! Disabled files get the extra suffix `.disabled`. What Nyx installed is remembered in a JSON file
//! next to `instance.json` (`mods.json`, `resourcepacks.json`, ...) so the UI can show names and icons.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use crate::download::{download_verified, DownloadTask};
use crate::instance::{Instance, Loader};
use crate::modrinth;
use crate::paths::Dirs;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Mod,
    ResourcePack,
    Shader,
    DataPack,
}

impl Kind {
    /// Modrinth project type
    pub fn project_type(self) -> &'static str {
        match self {
            Kind::Mod => "mod",
            Kind::ResourcePack => "resourcepack",
            Kind::Shader => "shader",
            Kind::DataPack => "datapack",
        }
    }

    /// Only mods are tied to a loader.
    pub fn loaders(self, loader: Loader) -> Option<&'static [&'static str]> {
        match self {
            Kind::Mod => loader.modrinth_loaders(),
            _ => None,
        }
    }

    fn extension(self) -> &'static str {
        if self == Kind::Mod {
            ".jar"
        } else {
            ".zip"
        }
    }

    fn records_file(self) -> &'static str {
        match self {
            Kind::Mod => "mods.json",
            Kind::ResourcePack => "resourcepacks.json",
            Kind::Shader => "shaders.json",
            Kind::DataPack => "datapacks.json",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Kind::Mod => "mod",
            Kind::ResourcePack => "resource pack",
            Kind::Shader => "shader",
            Kind::DataPack => "datapack",
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct InstalledMod {
    pub project_id: String,
    pub version_id: String,
    #[serde(default)]
    pub version_number: String,
    pub title: String,
    /// File name without `.disabled`
    pub filename: String,
    #[serde(default)]
    pub icon_url: Option<String>,
    /// Installed automatically because another mod needs it
    #[serde(default)]
    pub dependency: bool,
    /// Only for datapacks: the world they belong to
    #[serde(default)]
    pub world: Option<String>,
}

/// One file in the content folder. `title` and friends are only known for files Nyx installed or identified.
#[derive(Serialize, Debug, Clone)]
pub struct ModEntry {
    /// Actual file name on disk (ends with `.disabled` if switched off)
    pub filename: String,
    pub enabled: bool,
    pub title: Option<String>,
    pub project_id: Option<String>,
    pub version_id: Option<String>,
    /// Empty if unknown
    pub version_number: String,
    pub icon_url: Option<String>,
    pub dependency: bool,
}

#[derive(Serialize, Debug, Clone)]
pub struct UpdateInfo {
    pub filename: String,
    pub project_id: String,
    /// Newest compatible version
    pub version_id: String,
    pub version_number: String,
    /// The file on disk already is the newest version
    pub up_to_date: bool,
}

#[derive(Serialize, Debug, Clone)]
pub struct VersionInfo {
    pub id: String,
    pub version_number: String,
    pub version_type: String,
    pub date_published: String,
}

/// File names come from the UI or the network, so they must never contain a path.
pub(crate) fn safe_name(name: &str) -> Result<()> {
    if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\']) {
        bail!("invalid file name: {name}");
    }
    Ok(())
}

fn content_dir(dirs: &Dirs, inst: &Instance, kind: Kind, world: Option<&str>) -> Result<PathBuf> {
    let game = inst.game_dir(dirs);
    Ok(match kind {
        Kind::Mod => game.join("mods"),
        Kind::ResourcePack => game.join("resourcepacks"),
        Kind::Shader => game.join("shaderpacks"),
        Kind::DataPack => {
            let world = world.context("pick a world for datapacks")?;
            safe_name(world)?;
            game.join("saves").join(world).join("datapacks")
        }
    })
}

fn records_path(dirs: &Dirs, inst: &Instance, kind: Kind) -> PathBuf {
    dirs.instance_dir(&inst.id).join(kind.records_file())
}

async fn load_records(dirs: &Dirs, inst: &Instance, kind: Kind) -> Result<Vec<InstalledMod>> {
    match tokio::fs::read(records_path(dirs, inst, kind)).await {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.into()),
    }
}

async fn save_records(dirs: &Dirs, inst: &Instance, kind: Kind, records: &[InstalledMod]) -> Result<()> {
    tokio::fs::write(records_path(dirs, inst, kind), serde_json::to_vec_pretty(records)?).await?;
    Ok(())
}

/// Worlds of the instance (folders in `saves` that contain a `level.dat`).
pub async fn list_worlds(dirs: &Dirs, inst: &Instance) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let mut entries = match tokio::fs::read_dir(inst.game_dir(dirs).join("saves")).await {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(e.into()),
    };
    while let Some(entry) = entries.next_entry().await? {
        if entry.path().join("level.dat").is_file() {
            if let Some(name) = entry.file_name().to_str() {
                out.push(name.to_string());
            }
        }
    }
    out.sort_by_key(|w| w.to_lowercase());
    Ok(out)
}

/// `(file name on disk, name without .disabled, enabled)` for every matching file in the folder.
async fn scan(dir: &PathBuf, kind: Kind) -> Result<Vec<(String, String, bool)>> {
    let mut out = Vec::new();
    let mut entries = match tokio::fs::read_dir(dir).await {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(e.into()),
    };
    while let Some(entry) = entries.next_entry().await? {
        if !entry.file_type().await?.is_file() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        let (base, enabled) = match name.strip_suffix(".disabled") {
            Some(b) => (b.to_string(), false),
            None => (name.clone(), true),
        };
        if base.ends_with(kind.extension()) {
            out.push((name, base, enabled));
        }
    }
    Ok(out)
}

pub async fn list(dirs: &Dirs, inst: &Instance, kind: Kind, world: Option<&str>) -> Result<Vec<ModEntry>> {
    let dir = content_dir(dirs, inst, kind, world)?;
    let records = load_records(dirs, inst, kind).await?;
    let mut out = Vec::new();
    for (name, base, enabled) in scan(&dir, kind).await? {
        let record = records
            .iter()
            .find(|r| r.filename == base && r.world.as_deref() == world);
        out.push(ModEntry {
            filename: name,
            enabled,
            title: record.map(|r| r.title.clone()),
            project_id: record.map(|r| r.project_id.clone()),
            version_id: record.map(|r| r.version_id.clone()),
            version_number: record.map(|r| r.version_number.clone()).unwrap_or_default(),
            icon_url: record.and_then(|r| r.icon_url.clone()),
            dependency: record.is_some_and(|r| r.dependency),
        });
    }
    out.sort_by_key(|m| m.title.clone().unwrap_or_else(|| m.filename.clone()).to_lowercase());
    Ok(out)
}

/// Installs a project. Mods bring their required dependencies along.
/// Returns what was newly installed (empty if it was already there).
pub async fn install(
    client: &reqwest::Client,
    dirs: &Dirs,
    inst: &Instance,
    kind: Kind,
    world: Option<&str>,
    project_id: &str,
) -> Result<Vec<InstalledMod>> {
    if kind == Kind::Mod && inst.loader == Loader::Vanilla {
        bail!("mods need a mod loader (Fabric, Quilt, Forge or NeoForge)");
    }
    let dir = content_dir(dirs, inst, kind, world)?;
    tokio::fs::create_dir_all(&dir).await?;

    let world_owned = world.map(str::to_string);
    let mut records = load_records(dirs, inst, kind).await?;
    let mut seen: HashSet<String> = records
        .iter()
        .filter(|r| r.world == world_owned)
        .map(|r| r.project_id.clone())
        .collect();
    let mut added = Vec::new();
    let mut queue = VecDeque::from([(project_id.to_string(), false)]);
    // Files this call downloaded itself. If the install fails, they are removed again, so no orphan jar stays in mods/.
    let mut fresh: Vec<PathBuf> = Vec::new();

    let outcome: Result<()> = async {
        while let Some((pid, is_dependency)) = queue.pop_front() {
            if !seen.insert(pid.clone()) {
                continue;
            }
            let info = modrinth::project(client, &pid).await?;
            let versions =
                modrinth::project_versions(client, &pid, Some(&inst.mc_version), kind.loaders(inst.loader)).await?;
            let Some(version) = modrinth::pick_version(&versions) else {
                bail!("{} has no {} for Minecraft {}", info.title, kind.label(), inst.mc_version);
            };
            let file = version
                .files
                .iter()
                .find(|f| f.primary)
                .or(version.files.first())
                .with_context(|| format!("{} has no downloadable file", info.title))?;
            safe_name(&file.filename)?;

            let dest = dir.join(&file.filename);
            let existed = dest.exists();
            download_verified(
                client,
                &DownloadTask {
                    url: file.url.clone(),
                    dest: dest.clone(),
                    sha1: file.hashes.sha1.clone(),
                },
            )
            .await?;
            if !existed {
                fresh.push(dest);
            }

            if kind == Kind::Mod {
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
            }

            let record = InstalledMod {
                project_id: pid,
                version_id: version.id.clone(),
                version_number: version.version_number.clone(),
                title: info.title,
                filename: file.filename.clone(),
                icon_url: info.icon_url,
                dependency: is_dependency,
                world: world_owned.clone(),
            };
            records.push(record.clone());
            added.push(record);
        }
        Ok::<(), anyhow::Error>(())
    }
    .await;

    if let Err(e) = outcome {
        for path in fresh {
            let _ = tokio::fs::remove_file(&path).await;
        }
        return Err(e);
    }

    save_records(dirs, inst, kind, &records).await?;
    Ok(added)
}

/// Adds a mod that Nyx ships itself (not on Modrinth). An older copy with the same project id is replaced.
pub async fn add_bundled(
    dirs: &Dirs,
    inst: &Instance,
    project_id: &str,
    title: &str,
    version: &str,
    filename: &str,
    bytes: &[u8],
) -> Result<()> {
    safe_name(filename)?;
    let dir = content_dir(dirs, inst, Kind::Mod, None)?;
    tokio::fs::create_dir_all(&dir).await?;
    let mut records = load_records(dirs, inst, Kind::Mod).await?;
    for old in records.iter().filter(|r| r.project_id == project_id) {
        if old.filename != filename {
            let _ = tokio::fs::remove_file(dir.join(&old.filename)).await;
        }
    }
    records.retain(|r| r.project_id != project_id);
    tokio::fs::write(dir.join(filename), bytes).await?;
    let _ = tokio::fs::remove_file(dir.join(format!("{filename}.disabled"))).await;
    records.push(InstalledMod {
        project_id: project_id.to_string(),
        version_id: version.to_string(),
        version_number: version.to_string(),
        title: title.to_string(),
        filename: filename.to_string(),
        icon_url: None,
        dependency: false,
        world: None,
    });
    save_records(dirs, inst, Kind::Mod, &records).await
}

pub async fn set_enabled(
    dirs: &Dirs,
    inst: &Instance,
    kind: Kind,
    world: Option<&str>,
    filename: &str,
    enabled: bool,
) -> Result<()> {
    safe_name(filename)?;
    let dir = content_dir(dirs, inst, kind, world)?;
    let base = filename.strip_suffix(".disabled").unwrap_or(filename);
    let from = dir.join(filename);
    let to = if enabled { dir.join(base) } else { dir.join(format!("{base}.disabled")) };
    if from != to {
        tokio::fs::rename(from, to).await?;
    }
    Ok(())
}

pub async fn remove(
    dirs: &Dirs,
    inst: &Instance,
    kind: Kind,
    world: Option<&str>,
    filename: &str,
) -> Result<()> {
    safe_name(filename)?;
    let dir = content_dir(dirs, inst, kind, world)?;
    tokio::fs::remove_file(dir.join(filename)).await?;
    let base = filename.strip_suffix(".disabled").unwrap_or(filename);
    let mut records = load_records(dirs, inst, kind).await?;
    records.retain(|r| !(r.filename == base && r.world.as_deref() == world));
    save_records(dirs, inst, kind, &records).await
}

/// Compares every file in the folder with Modrinth (by SHA1) and reports the newest compatible version.
pub async fn check_updates(
    client: &reqwest::Client,
    dirs: &Dirs,
    inst: &Instance,
    kind: Kind,
    world: Option<&str>,
) -> Result<Vec<UpdateInfo>> {
    let dir = content_dir(dirs, inst, kind, world)?;
    let mut by_hash: HashMap<String, String> = HashMap::new();
    for (name, _, _) in scan(&dir, kind).await? {
        let bytes = tokio::fs::read(dir.join(&name)).await?;
        by_hash.insert(hex::encode(Sha1::digest(&bytes)), name);
    }
    let hashes: Vec<String> = by_hash.keys().cloned().collect();
    let latest = modrinth::latest_by_hash(client, &hashes, kind.loaders(inst.loader), &inst.mc_version).await?;

    let mut out = Vec::new();
    for (hash, filename) in by_hash {
        if let Some(v) = latest.get(&hash) {
            let up_to_date = v.files.iter().any(|f| f.hashes.sha1.as_deref() == Some(hash.as_str()));
            out.push(UpdateInfo {
                filename,
                project_id: v.project_id.clone(),
                version_id: v.id.clone(),
                version_number: v.version_number.clone(),
                up_to_date,
            });
        }
    }
    Ok(out)
}

/// All compatible versions of a project, newest first.
pub async fn list_versions(
    client: &reqwest::Client,
    inst: &Instance,
    kind: Kind,
    project_id: &str,
) -> Result<Vec<VersionInfo>> {
    let versions =
        modrinth::project_versions(client, project_id, Some(&inst.mc_version), kind.loaders(inst.loader)).await?;
    Ok(versions
        .into_iter()
        .map(|v| VersionInfo {
            id: v.id,
            version_number: v.version_number,
            version_type: v.version_type,
            date_published: v.date_published,
        })
        .collect())
}

/// Replaces an installed file with another version of the same project (update, downgrade or any choice).
/// A disabled file stays disabled.
pub async fn set_version(
    client: &reqwest::Client,
    dirs: &Dirs,
    inst: &Instance,
    kind: Kind,
    world: Option<&str>,
    filename: &str,
    version_id: &str,
) -> Result<InstalledMod> {
    safe_name(filename)?;
    let dir = content_dir(dirs, inst, kind, world)?;
    let version = modrinth::version(client, version_id).await?;
    let file = version
        .files
        .iter()
        .find(|f| f.primary)
        .or(version.files.first())
        .context("this version has no downloadable file")?;
    safe_name(&file.filename)?;

    let was_disabled = filename.ends_with(".disabled");
    let old_base = filename.strip_suffix(".disabled").unwrap_or(filename).to_string();

    download_verified(
        client,
        &DownloadTask {
            url: file.url.clone(),
            dest: dir.join(&file.filename),
            sha1: file.hashes.sha1.clone(),
        },
    )
    .await?;
    if old_base != file.filename {
        match tokio::fs::remove_file(dir.join(filename)).await {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    if was_disabled {
        tokio::fs::rename(dir.join(&file.filename), dir.join(format!("{}.disabled", file.filename))).await?;
    }

    let world_owned = world.map(str::to_string);
    let mut records = load_records(dirs, inst, kind).await?;
    let existing = records
        .iter()
        .position(|r| r.filename == old_base && r.world == world_owned);
    let record = match existing {
        Some(i) => {
            records[i].version_id = version.id.clone();
            records[i].version_number = version.version_number.clone();
            records[i].filename = file.filename.clone();
            records[i].clone()
        }
        None => {
            let info = modrinth::project(client, &version.project_id).await?;
            let record = InstalledMod {
                project_id: version.project_id.clone(),
                version_id: version.id.clone(),
                version_number: version.version_number.clone(),
                title: info.title,
                filename: file.filename.clone(),
                icon_url: info.icon_url,
                dependency: false,
                world: world_owned,
            };
            records.push(record.clone());
            record
        }
    };
    save_records(dirs, inst, kind, &records).await?;
    Ok(record)
}

/// Looks up files that Nyx did not install itself (for example from a modpack) on Modrinth
/// and remembers their names and icons.
pub async fn identify_installed(
    client: &reqwest::Client,
    dirs: &Dirs,
    inst: &Instance,
    kind: Kind,
    world: Option<&str>,
) -> Result<()> {
    let dir = content_dir(dirs, inst, kind, world)?;
    let mut records = load_records(dirs, inst, kind).await?;
    let world_owned = world.map(str::to_string);

    let mut files: Vec<(String, String)> = Vec::new(); // (hash, base name)
    let present = scan(&dir, kind).await?;
    let present_bases: HashSet<String> = present.iter().map(|(_, b, _)| b.clone()).collect();
    records.retain(|r| r.world != world_owned || present_bases.contains(&r.filename));
    for (name, base, _) in present {
        if records.iter().any(|r| r.filename == base && r.world == world_owned) {
            continue;
        }
        let bytes = tokio::fs::read(dir.join(&name)).await?;
        files.push((hex::encode(Sha1::digest(&bytes)), base));
    }
    let hashes: Vec<String> = files.iter().map(|(h, _)| h.clone()).collect();
    let versions = modrinth::versions_by_hash(client, &hashes).await?;
    let mut ids: Vec<String> = versions.values().map(|v| v.project_id.clone()).collect();
    ids.sort();
    ids.dedup();
    let projects: HashMap<String, modrinth::Project> = modrinth::projects(client, &ids)
        .await?
        .into_iter()
        .map(|p| (p.id.clone(), p))
        .collect();

    for (hash, base) in files {
        let Some(v) = versions.get(&hash) else { continue };
        let Some(p) = projects.get(&v.project_id) else { continue };
        records.push(InstalledMod {
            project_id: v.project_id.clone(),
            version_id: v.id.clone(),
            version_number: v.version_number.clone(),
            title: p.title.clone(),
            filename: base,
            icon_url: p.icon_url.clone(),
            dependency: false,
            world: world_owned.clone(),
        });
    }
    save_records(dirs, inst, kind, &records).await
}