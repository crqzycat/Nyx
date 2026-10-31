//! Modrinth modpacks (`.mrpack`): creates a new instance with everything the pack contains.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use sha2::Sha512;

use crate::download::{download_all, download_verified, DownloadTask};
use crate::instance::{Instance, Loader};
use crate::modrinth;
use crate::mods::{self, Kind};
use crate::paths::Dirs;

/// Loaders Nyx can install. Modpacks for others are not offered.
pub const MODPACK_LOADERS: [&str; 4] = ["fabric", "quilt", "forge", "neoforge"];

/// Downloads in a pack may only come from these hosts (Modrinth's modpack rules).
const ALLOWED_HOSTS: [&str; 4] = [
    "https://cdn.modrinth.com/",
    "https://github.com/",
    "https://raw.githubusercontent.com/",
    "https://gitlab.com/",
];

#[derive(Deserialize)]
struct Index {
    name: String,
    files: Vec<PackFile>,
    dependencies: HashMap<String, String>,
}

#[derive(Deserialize)]
struct PackFile {
    path: String,
    hashes: PackHashes,
    #[serde(default)]
    env: Option<PackEnv>,
    downloads: Vec<String>,
}

#[derive(Deserialize)]
struct PackHashes {
    sha1: String,
}

#[derive(Deserialize)]
struct PackEnv {
    #[serde(default)]
    client: String,
}

fn read_index(path: &Path) -> Result<Index> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let mut file = zip
        .by_name("modrinth.index.json")
        .context("not a Modrinth modpack (modrinth.index.json is missing)")?;
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    Ok(serde_json::from_str(&text)?)
}

/// Pack paths must stay inside the game folder.
fn safe_rel(path: &str) -> Result<PathBuf> {
    let p = Path::new(path);
    if p.as_os_str().is_empty() || !p.components().all(|c| matches!(c, Component::Normal(_))) {
        bail!("unsafe path in modpack: {path}");
    }
    Ok(p.to_path_buf())
}

/// Copies `overrides/` and then `client-overrides/` into the game folder.
fn extract_overrides(pack: &Path, dest: &Path) -> Result<()> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(pack)?)?;
    for prefix in ["overrides", "client-overrides"] {
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i)?;
            if entry.is_dir() {
                continue;
            }
            let Some(name) = entry.enclosed_name() else {
                continue;
            };
            let Ok(rel) = name.strip_prefix(prefix) else {
                continue;
            };
            let out = dest.join(rel);
            if let Some(parent) = out.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut file = std::fs::File::create(&out)?;
            std::io::copy(&mut entry, &mut file)?;
        }
    }
    Ok(())
}

async fn fill_instance(
    client: &reqwest::Client,
    dirs: &Dirs,
    instance: &Instance,
    pack: &Path,
    index: &Index,
    on_progress: impl FnMut(usize, usize),
) -> Result<()> {
    let game_dir = instance.game_dir(dirs);
    let mut tasks = Vec::new();
    for f in &index.files {
        if f.env.as_ref().is_some_and(|e| e.client == "unsupported") {
            continue;
        }
        let rel = safe_rel(&f.path)?;
        let url = f
            .downloads
            .iter()
            .find(|u| ALLOWED_HOSTS.iter().any(|h| u.starts_with(h)))
            .with_context(|| format!("no allowed download source for {}", f.path))?;
        tasks.push(DownloadTask {
            url: url.clone(),
            dest: game_dir.join(rel),
            sha1: Some(f.hashes.sha1.clone()),
        });
    }
    download_all(client, tasks, 8, on_progress).await?;

    let pack = pack.to_path_buf();
    tokio::task::spawn_blocking(move || extract_overrides(&pack, &game_dir)).await??;
    Ok(())
}

/// Creates an instance from a `.mrpack` file. Supports Vanilla and Fabric packs.
/// If anything fails the half-finished instance is deleted again.
pub async fn import_mrpack(
    client: &reqwest::Client,
    dirs: &Dirs,
    pack: &Path,
    on_progress: impl FnMut(usize, usize),
) -> Result<Instance> {
    let index = {
        let pack = pack.to_path_buf();
        tokio::task::spawn_blocking(move || read_index(&pack)).await??
    };
    let mc = index
        .dependencies
        .get("minecraft")
        .context("the pack does not name a Minecraft version")?
        .clone();
    let (loader, loader_version) = [
        ("fabric-loader", Loader::Fabric),
        ("quilt-loader", Loader::Quilt),
        ("neoforge", Loader::NeoForge),
        ("forge", Loader::Forge),
    ]
    .into_iter()
    .find_map(|(key, loader)| index.dependencies.get(key).map(|v| (loader, Some(v.clone()))))
    .unwrap_or((Loader::Vanilla, None));

    let name: String = index.name.chars().take(40).collect();
    let mut instance = Instance::create(dirs, &name, &mc, loader).await?;
    instance.loader_version = loader_version;
    instance.save(dirs).await?;

    if let Err(e) = fill_instance(client, dirs, &instance, pack, &index, on_progress).await {
        let _ = Instance::delete(dirs, &instance.id).await;
        return Err(e);
    }
    // Names and icons for the mods list; not essential, so errors are ignored (for example offline)
    let _ = mods::identify_installed(client, dirs, &instance, Kind::Mod, None).await;
    Ok(instance)
}

/// Downloads the newest Fabric version of a Modrinth modpack and imports it.
pub async fn install_modpack(
    client: &reqwest::Client,
    dirs: &Dirs,
    project_id: &str,
    on_progress: impl FnMut(usize, usize),
) -> Result<Instance> {
    let versions = modrinth::project_versions(client, project_id, None, Some(&MODPACK_LOADERS)).await?;
    let version = modrinth::pick_version(&versions).context("this modpack has no version for a loader Nyx supports")?;
    let file = version
        .files
        .iter()
        .find(|f| f.primary)
        .or(version.files.first())
        .context("this modpack version has no file")?;
    if !file.filename.ends_with(".mrpack") {
        bail!("unexpected file type: {}", file.filename);
    }
    mods::safe_name(&file.filename)?;

    let dest = dirs.root.join("downloads").join(&file.filename);
    download_verified(
        client,
        &DownloadTask {
            url: file.url.clone(),
            dest: dest.clone(),
            sha1: file.hashes.sha1.clone(),
        },
    )
    .await?;
    let result = import_mrpack(client, dirs, &dest, on_progress).await;
    let _ = tokio::fs::remove_file(&dest).await;
    result
}

// ---------------------------------------------------------------- export

#[derive(Serialize, Debug, Clone)]
pub struct ExportSummary {
    /// Files that the pack downloads from Modrinth
    pub linked: usize,
    /// Files copied into the pack itself (not found on Modrinth, configs)
    pub included: usize,
}

struct LocalFile {
    rel: String,
    path: PathBuf,
    sha1: String,
    sha512: String,
    size: u64,
}

/// Mods, resource packs and shaders that are switched on, with their hashes.
fn collect_content(game: &Path) -> Result<Vec<LocalFile>> {
    let mut out = Vec::new();
    for (folder, ext) in [("mods", ".jar"), ("resourcepacks", ".zip"), ("shaderpacks", ".zip")] {
        let Ok(entries) = std::fs::read_dir(game.join(folder)) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.ends_with(ext) || !entry.path().is_file() {
                continue;
            }
            let bytes = std::fs::read(entry.path())?;
            out.push(LocalFile {
                rel: format!("{folder}/{name}"),
                path: entry.path(),
                sha1: hex::encode(Sha1::digest(&bytes)),
                sha512: hex::encode(Sha512::digest(&bytes)),
                size: bytes.len() as u64,
            });
        }
    }
    Ok(out)
}

/// `config/` and `options.txt` go into the pack as overrides.
fn collect_extra(game: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_extra(game, &path, out);
        } else if let Ok(rel) = path.strip_prefix(game) {
            out.push((format!("overrides/{}", rel.to_string_lossy().replace('\\', "/")), path.clone()));
        }
    }
}

/// Writes the instance as a `.mrpack`. Content known to Modrinth is linked (small file, always the right
/// version); everything else is copied into the pack. Needs internet for the lookup.
pub async fn export_mrpack(
    client: &reqwest::Client,
    dirs: &Dirs,
    inst: &Instance,
    dest: &Path,
) -> Result<ExportSummary> {
    let game = inst.game_dir(dirs);
    let (locals, extra) = {
        let game = game.clone();
        tokio::task::spawn_blocking(move || -> Result<(Vec<LocalFile>, Vec<(String, PathBuf)>)> {
            let locals = collect_content(&game)?;
            let mut extra = Vec::new();
            collect_extra(&game, &game.join("config"), &mut extra);
            if game.join("options.txt").is_file() {
                extra.push(("overrides/options.txt".to_string(), game.join("options.txt")));
            }
            Ok((locals, extra))
        })
        .await??
    };

    let hashes: Vec<String> = locals.iter().map(|l| l.sha1.clone()).collect();
    let found = modrinth::versions_by_hash(client, &hashes)
        .await
        .context("could not look the files up on Modrinth (no internet?)")?;

    let mut files = Vec::new();
    let mut overrides = extra;
    let mut linked = 0;
    for l in &locals {
        let url = found
            .get(&l.sha1)
            .and_then(|v| v.files.iter().find(|f| f.hashes.sha1.as_deref() == Some(l.sha1.as_str())))
            .map(|f| f.url.clone());
        match url {
            Some(url) => {
                linked += 1;
                files.push(serde_json::json!({
                    "path": l.rel,
                    "hashes": { "sha1": l.sha1, "sha512": l.sha512 },
                    "env": { "client": "required", "server": "required" },
                    "downloads": [url],
                    "fileSize": l.size
                }));
            }
            None => overrides.push((format!("overrides/{}", l.rel), l.path.clone())),
        }
    }

    let mut dependencies = serde_json::Map::new();
    dependencies.insert("minecraft".into(), inst.mc_version.clone().into());
    let dependency_key = match inst.loader {
        Loader::Vanilla => None,
        Loader::Fabric => Some("fabric-loader"),
        Loader::Quilt => Some("quilt-loader"),
        Loader::Forge => Some("forge"),
        Loader::NeoForge => Some("neoforge"),
    };
    if let Some(key) = dependency_key {
        let loader = match &inst.loader_version {
            Some(v) => v.clone(),
            None => crate::loaders::latest_loader(client, inst.loader, &inst.mc_version).await?,
        };
        dependencies.insert(key.into(), loader.into());
    }
    let index = serde_json::json!({
        "formatVersion": 1,
        "game": "minecraft",
        "versionId": "1.0.0",
        "name": inst.name,
        "summary": format!("Exported from Nyx ({})", inst.name),
        "files": files,
        "dependencies": dependencies,
    });

    let included = overrides.len();
    let dest = dest.to_path_buf();
    tokio::task::spawn_blocking(move || -> Result<()> {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&dest)?);
        let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("modrinth.index.json", options)?;
        zip.write_all(&serde_json::to_vec_pretty(&index)?)?;
        for (name, path) in overrides {
            zip.start_file(name, options)?;
            std::io::copy(&mut std::fs::File::open(path)?, &mut zip)?;
        }
        zip.finish()?;
        Ok(())
    })
    .await??;

    Ok(ExportSummary { linked, included })
}
