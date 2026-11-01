//! Instances: one folder per profile with its own version, loader, memory settings, mods and worlds.
//!
//! Layout: `<root>/instances/<id>/instance.json` and `<root>/instances/<id>/game/` (the game directory).

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use base64::Engine;
use serde::{Deserialize, Serialize};

use crate::auth::Account;
use crate::fabric;
use crate::forge::{self, Flavor};
use crate::loaders;
use crate::install::install_version;
use crate::java::ensure_java;
use crate::launch::{prepare_launch, spawn_game, LaunchOptions};
use crate::paths::Dirs;
use crate::rules::Os;
use crate::settings::Settings;
use crate::version::load_version_by_id;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Loader {
    Vanilla,
    Fabric,
    Quilt,
    Forge,
    NeoForge,
}

impl Loader {
    pub fn parse(s: &str) -> Loader {
        match s {
            "fabric" => Loader::Fabric,
            "quilt" => Loader::Quilt,
            "forge" => Loader::Forge,
            "neoforge" => Loader::NeoForge,
            _ => Loader::Vanilla,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Loader::Vanilla => "Vanilla",
            Loader::Fabric => "Fabric",
            Loader::Quilt => "Quilt",
            Loader::Forge => "Forge",
            Loader::NeoForge => "NeoForge",
        }
    }

    /// Forge and NeoForge are installed by running their installer.
    pub fn uses_installer(self) -> bool {
        matches!(self, Loader::Forge | Loader::NeoForge)
    }

    /// The loader names Modrinth uses for mods. Quilt can load Fabric mods as well.
    pub fn modrinth_loaders(self) -> Option<&'static [&'static str]> {
        match self {
            Loader::Vanilla => None,
            Loader::Fabric => Some(&["fabric"]),
            Loader::Quilt => Some(&["quilt", "fabric"]),
            Loader::Forge => Some(&["forge"]),
            Loader::NeoForge => Some(&["neoforge"]),
        }
    }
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
    /// Set when the instance was created from a Modrinth modpack
    #[serde(default)]
    pub modpack: Option<ModpackSource>,
}

/// Where a modpack instance came from, so Nyx can look for updates.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct ModpackSource {
    pub project_id: String,
    pub version_id: String,
    pub version_number: String,
    pub title: String,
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
        let settings = Settings::load(dirs).await;
        let instance = Instance {
            id,
            name: name.to_string(),
            mc_version: mc_version.to_string(),
            loader,
            loader_version: None,
            min_mem_mb: settings.default_min_mem_mb,
            max_mem_mb: settings.default_max_mem_mb,
            extra_jvm_args: Vec::new(),
            played_secs: 0,
            last_played: None,
            modpack: None,
        };
        instance.save(dirs).await?;
        Ok(instance)
    }

    /// Copies the whole instance (worlds, mods, settings) under a new name.
    pub async fn duplicate(&self, dirs: &Dirs) -> Result<Instance> {
        let name: String = format!("{} (copy)", self.name).chars().take(40).collect();
        let base = slugify(&name);
        let mut id = base.clone();
        let mut n = 2;
        while tokio::fs::try_exists(dirs.instance_dir(&id)).await? {
            id = format!("{base}-{n}");
            n += 1;
        }
        let mut copy = self.clone();
        copy.id = id;
        copy.name = name;
        copy.played_secs = 0;
        copy.last_played = None;

        let src = dirs.instance_dir(&self.id);
        let dst = dirs.instance_dir(&copy.id);
        let result = tokio::task::spawn_blocking(move || copy_dir_all(&src, &dst)).await?;
        if let Err(e) = result {
            let _ = tokio::fs::remove_dir_all(dirs.instance_dir(&copy.id)).await;
            return Err(e);
        }
        copy.save(dirs).await?;
        Ok(copy)
    }

    /// Switches Minecraft version and/or loader. Mods are left alone.
    /// For Fabric an empty loader version means "newest one at the next launch".
    pub async fn change_installation(
        &mut self,
        dirs: &Dirs,
        mc_version: String,
        loader: Loader,
        loader_version: Option<String>,
    ) -> Result<()> {
        self.mc_version = mc_version;
        self.loader = loader;
        self.loader_version = if loader == Loader::Vanilla { None } else { loader_version };
        self.save(dirs).await
    }

    async fn icon_path(&self, dirs: &Dirs) -> Option<PathBuf> {
        for ext in ICON_EXTS {
            let p = dirs.instance_dir(&self.id).join(format!("icon.{ext}"));
            if tokio::fs::try_exists(&p).await.unwrap_or(false) {
                return Some(p);
            }
        }
        None
    }

    /// The custom icon as a `data:` URL, if the instance has one.
    pub async fn icon_data_url(&self, dirs: &Dirs) -> Option<String> {
        let path = self.icon_path(dirs).await?;
        let bytes = tokio::fs::read(&path).await.ok()?;
        let ext = path.extension()?.to_str()?;
        Some(data_url(mime_for(ext), &bytes))
    }

    /// Copies an image (png, jpg, webp or gif, at most 512 KB) in as the instance icon.
    pub async fn set_icon(&self, dirs: &Dirs, source: &Path) -> Result<String> {
        let ext = source
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_lowercase)
            .filter(|e| ICON_EXTS.contains(&e.as_str()))
            .context("please pick a png, jpg, webp or gif image")?;
        if tokio::fs::metadata(source).await?.len() > 512 * 1024 {
            bail!("please pick an image up to 512 KB");
        }
        self.clear_icon(dirs).await?;
        let dest = dirs.instance_dir(&self.id).join(format!("icon.{ext}"));
        tokio::fs::copy(source, &dest).await?;
        Ok(data_url(mime_for(&ext), &tokio::fs::read(&dest).await?))
    }

    pub async fn clear_icon(&self, dirs: &Dirs) -> Result<()> {
        while let Some(p) = self.icon_path(dirs).await {
            tokio::fs::remove_file(p).await?;
        }
        Ok(())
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

/// The loader version of an instance. Chosen on the first launch and then kept, so loader updates never
/// happen silently.
async fn pinned_loader_version(client: &reqwest::Client, dirs: &Dirs, instance: &mut Instance) -> Result<String> {
    if let Some(v) = &instance.loader_version {
        return Ok(v.clone());
    }
    let v = loaders::latest_loader(client, instance.loader, &instance.mc_version).await?;
    instance.loader_version = Some(v.clone());
    instance.save(dirs).await?;
    Ok(v)
}

/// Installs everything the instance needs (version, loader, libraries, assets, Java) and starts it.
pub async fn launch_instance(
    client: &reqwest::Client,
    dirs: &Dirs,
    instance: &mut Instance,
    auth: Auth<'_>,
    quick_play_world: Option<&str>,
    mut on_progress: impl FnMut(usize, usize),
) -> Result<tokio::process::Child> {
    let os = Os::current();
    // No internet needed once the version was downloaded
    let vanilla = load_version_by_id(client, dirs, &instance.mc_version).await?;

    let major = vanilla.java_version.as_ref().map(|j| j.major_version).unwrap_or(8);
    let settings = Settings::load(dirs).await;
    let java = match settings.java_path.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) => {
            let path = PathBuf::from(p);
            match crate::java::java_major(&path).await {
                Some(found) if found >= major => path,
                Some(found) => bail!(
                    "The Java from your settings is version {found}, but Minecraft {} needs Java {major} or newer",
                    instance.mc_version
                ),
                None => bail!("The Java from your settings does not work: {p}"),
            }
        }
        None => ensure_java(client, dirs, major, &os).await?,
    };

    let version = match instance.loader {
        Loader::Vanilla => vanilla,
        Loader::Fabric | Loader::Quilt => {
            let meta = if instance.loader == Loader::Quilt { &fabric::QUILT } else { &fabric::FABRIC };
            let loader_version = pinned_loader_version(client, dirs, instance).await?;
            fabric::load_version(client, dirs, meta, &vanilla, &loader_version).await?
        }
        Loader::Forge | Loader::NeoForge => {
            // The installer needs the vanilla files (client jar and version JSON)
            install_version(client, dirs, &vanilla, &os, &mut on_progress).await?;
            let loader_version = pinned_loader_version(client, dirs, instance).await?;
            let flavor = if instance.loader == Loader::Forge { Flavor::Forge } else { Flavor::NeoForge };
            forge::load(client, dirs, flavor, &vanilla, &loader_version, &java, || on_progress(0, 0)).await?
        }
    };

    let mut installed = install_version(client, dirs, &version, &os, &mut on_progress).await?;

    if instance.loader.uses_installer() {
        // Like the official launcher: the game jar sits under the name of the merged version
        // (Forge's ignore list refers to `${version_name}.jar`).
        let own = dirs.client_jar(&version.id);
        if !tokio::fs::try_exists(&own).await? {
            if let Some(parent) = own.parent() {
                tokio::fs::create_dir_all(parent).await?;
            }
            tokio::fs::copy(&installed.client_jar, &own).await?;
        }
        installed.client_jar = own;
    }

    let game_dir = instance.game_dir(dirs);
    let mut opts = match auth {
        Auth::Offline(name) => LaunchOptions::offline(java, game_dir, name),
        Auth::Online(account) => LaunchOptions::online(java, game_dir, account),
    };
    opts.min_mem_mb = instance.min_mem_mb;
    opts.max_mem_mb = instance.max_mem_mb;
    opts.extra_jvm_args = instance.extra_jvm_args.clone();
    if let Some(world) = quick_play_world {
        opts.extra_game_args = vec!["--quickPlaySingleplayer".to_string(), world.to_string()];
    }

    let cmd = prepare_launch(&version, &installed, dirs, &opts, &os).await?;
    spawn_game(&cmd)
}

const ICON_EXTS: [&str; 5] = ["png", "jpg", "jpeg", "webp", "gif"];

fn mime_for(ext: &str) -> &'static str {
    match ext {
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => "image/png",
    }
}

/// `data:` URL for showing a small image in the UI.
pub fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
}

fn copy_dir_all(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let to = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_all(&entry.path(), &to)?;
        } else {
            std::fs::copy(entry.path(), &to)?;
        }
    }
    Ok(())
}
