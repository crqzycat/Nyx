//! Instances: one folder per profile with its own version, loader, memory settings, mods and worlds.
//!
//! Layout: `<root>/instances/<id>/instance.json` and `<root>/instances/<id>/game/` (the game directory).

use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::auth::Account;
use crate::fabric;
use crate::install::install_version;
use crate::java::ensure_java;
use crate::launch::{prepare_launch, spawn_game, LaunchOptions};
use crate::manifest::fetch_manifest;
use crate::paths::Dirs;
use crate::rules::Os;
use crate::version::load_version;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Loader {
    Vanilla,
    Fabric,
}

fn default_min() -> u32 {
    512
}

fn default_max() -> u32 {
    2048
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Instance {
    /// Folder name, derived from the name when created. Never changes.
    pub id: String,
    pub name: String,
    pub mc_version: String,
    pub loader: Loader,
    /// Pinned loader version, filled in on first launch so updates never happen silently.
    #[serde(default)]
    pub loader_version: Option<String>,
    #[serde(default = "default_min")]
    pub min_mem_mb: u32,
    #[serde(default = "default_max")]
    pub max_mem_mb: u32,
    #[serde(default)]
    pub extra_jvm_args: Vec<String>,
    /// Total time the game ran, in seconds
    #[serde(default)]
    pub played_secs: u64,
    /// Unix timestamp (seconds) of the last time the game was closed
    #[serde(default)]
    pub last_played: Option<u64>,
}

/// How the player signs in when launching.
pub enum Auth<'a> {
    Offline(&'a str),
    Online(&'a Account),
}

fn slugify(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        "instance".to_string()
    } else {
        out
    }
}

/// Ids are used as folder names, so only `a-z`, `0-9` and `-` are accepted.
fn validate_id(id: &str) -> Result<()> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        bail!("invalid instance id: {id}");
    }
    Ok(())
}

impl Instance {
    pub async fn create(dirs: &Dirs, name: &str, mc_version: &str, loader: Loader) -> Result<Instance> {
        let base = slugify(name);
        let mut id = base.clone();
        let mut n = 2;
        while tokio::fs::try_exists(dirs.instance_dir(&id)).await? {
            id = format!("{base}-{n}");
            n += 1;
        }
        let instance = Instance {
            id,
            name: name.to_string(),
            mc_version: mc_version.to_string(),
            loader,
            loader_version: None,
            min_mem_mb: default_min(),
            max_mem_mb: default_max(),
            extra_jvm_args: Vec::new(),
            played_secs: 0,
            last_played: None,
        };
        instance.save(dirs).await?;
        Ok(instance)
    }

    pub fn game_dir(&self, dirs: &Dirs) -> PathBuf {
        dirs.instance_dir(&self.id).join("game")
    }

    pub async fn save(&self, dirs: &Dirs) -> Result<()> {
        validate_id(&self.id)?;
        tokio::fs::create_dir_all(self.game_dir(dirs)).await?;
        let path = dirs.instance_dir(&self.id).join("instance.json");
        tokio::fs::write(path, serde_json::to_vec_pretty(self)?).await?;
        Ok(())
    }

    pub async fn load(dirs: &Dirs, id: &str) -> Result<Instance> {
        validate_id(id)?;
        let path = dirs.instance_dir(id).join("instance.json");
        let bytes = tokio::fs::read(&path)
            .await
            .with_context(|| format!("instance '{id}' not found"))?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    /// All instances, sorted by name. Folders without a valid `instance.json` are skipped.
    pub async fn list(dirs: &Dirs) -> Result<Vec<Instance>> {
        let mut out = Vec::new();
        let mut entries = match tokio::fs::read_dir(dirs.instances_dir()).await {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
            Err(e) => return Err(e.into()),
        };
        while let Some(entry) = entries.next_entry().await? {
            let Some(id) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if let Ok(instance) = Instance::load(dirs, &id).await {
                out.push(instance);
            }
        }
        out.sort_by_key(|i| i.name.to_lowercase());
        Ok(out)
    }

    /// Deletes the instance folder including worlds and mods.
    pub async fn delete(dirs: &Dirs, id: &str) -> Result<()> {
        validate_id(id)?;
        tokio::fs::remove_dir_all(dirs.instance_dir(id)).await?;
        Ok(())
    }
}

/// Installs everything the instance needs (version, loader, libraries, assets, Java) and starts it.
pub async fn launch_instance(
    client: &reqwest::Client,
    dirs: &Dirs,
    instance: &mut Instance,
    auth: Auth<'_>,
    on_progress: impl FnMut(usize, usize),
) -> Result<tokio::process::Child> {
    let os = Os::current();
    let manifest = fetch_manifest(client).await?;
    let entry = manifest
        .find(&instance.mc_version)
        .with_context(|| format!("unknown Minecraft version {}", instance.mc_version))?;
    let vanilla = load_version(client, dirs, entry).await?;

    let version = match instance.loader {
        Loader::Vanilla => vanilla,
        Loader::Fabric => {
            let loader_version = match &instance.loader_version {
                Some(v) => v.clone(),
                None => {
                    let v = fabric::latest_loader(client, &instance.mc_version).await?;
                    instance.loader_version = Some(v.clone());
                    instance.save(dirs).await?;
                    v
                }
            };
            fabric::load_fabric_version(client, dirs, &vanilla, &loader_version).await?
        }
    };

    let installed = install_version(client, dirs, &version, &os, on_progress).await?;

    let major = version.java_version.as_ref().map(|j| j.major_version).unwrap_or(8);
    let java = ensure_java(client, dirs, major, &os).await?;

    let game_dir = instance.game_dir(dirs);
    let mut opts = match auth {
        Auth::Offline(name) => LaunchOptions::offline(java, game_dir, name),
        Auth::Online(account) => LaunchOptions::online(java, game_dir, account),
    };
    opts.min_mem_mb = instance.min_mem_mb;
    opts.max_mem_mb = instance.max_mem_mb;
    opts.extra_jvm_args = instance.extra_jvm_args.clone();

    let cmd = prepare_launch(&version, &installed, dirs, &opts, &os).await?;
    spawn_game(&cmd)
}
