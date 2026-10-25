//! Worlds and a small file browser for the game folder of an instance.

use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{bail, Context, Result};
use serde::Serialize;

use crate::instance::{data_url, Instance};
use crate::paths::Dirs;

fn secs(t: std::io::Result<std::time::SystemTime>) -> Option<u64> {
    t.ok()?.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs())
}

#[derive(Serialize, Debug, Clone)]
pub struct WorldInfo {
    /// Folder name inside `saves`
    pub folder: String,
    /// `icon.png` of the world as a `data:` URL
    pub icon: Option<String>,
    /// Unix seconds, from `level.dat`
    pub last_modified: Option<u64>,
}

/// Worlds of the instance, most recently played first.
pub async fn list_world_infos(dirs: &Dirs, inst: &Instance) -> Result<Vec<WorldInfo>> {
    let mut out = Vec::new();
    let mut entries = match tokio::fs::read_dir(inst.game_dir(dirs).join("saves")).await {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(e.into()),
    };
    while let Some(entry) = entries.next_entry().await? {
        let level = entry.path().join("level.dat");
        let Ok(meta) = tokio::fs::metadata(&level).await else {
            continue;
        };
        let Some(folder) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        let icon = match tokio::fs::read(entry.path().join("icon.png")).await {
            Ok(bytes) if bytes.len() < 300 * 1024 => Some(data_url("image/png", &bytes)),
            _ => None,
        };
        out.push(WorldInfo { folder, icon, last_modified: secs(meta.modified()) });
    }
    out.sort_by(|a, b| b.last_modified.cmp(&a.last_modified));
    Ok(out)
}

/// Folder of a world, only if it really is a world of this instance.
pub async fn world_dir(dirs: &Dirs, inst: &Instance, folder: &str) -> Result<PathBuf> {
    let dir = resolve(dirs, inst, &format!("saves/{folder}"))?;
    if !tokio::fs::try_exists(dir.join("level.dat")).await? {
        bail!("world '{folder}' not found");
    }
    Ok(dir)
}

#[derive(Serialize, Debug, Clone)]
pub struct FileEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<u64>,
}

/// `rel` is a path inside the game folder (`""` is the folder itself). Anything that could leave it is rejected.
pub fn resolve(dirs: &Dirs, inst: &Instance, rel: &str) -> Result<PathBuf> {
    let base = inst.game_dir(dirs);
    if rel.is_empty() {
        return Ok(base);
    }
    let p = Path::new(rel);
    if !p.components().all(|c| matches!(c, Component::Normal(_))) {
        bail!("invalid path: {rel}");
    }
    Ok(base.join(p))
}

/// Folders first, then files, both sorted by name.
pub async fn list_dir(dirs: &Dirs, inst: &Instance, rel: &str) -> Result<Vec<FileEntry>> {
    let dir = resolve(dirs, inst, rel)?;
    let mut out = Vec::new();
    let mut entries = match tokio::fs::read_dir(&dir).await {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(e.into()),
    };
    while let Some(entry) = entries.next_entry().await? {
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        let Ok(meta) = entry.metadata().await else {
            continue;
        };
        out.push(FileEntry {
            name,
            is_dir: meta.is_dir(),
            size: if meta.is_dir() { 0 } else { meta.len() },
            modified: secs(meta.modified()),
        });
    }
    out.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(out)
}

pub async fn delete_path(dirs: &Dirs, inst: &Instance, rel: &str) -> Result<()> {
    if rel.is_empty() {
        bail!("the game folder itself cannot be deleted here");
    }
    let path = resolve(dirs, inst, rel)?;
    if tokio::fs::metadata(&path).await?.is_dir() {
        tokio::fs::remove_dir_all(path).await?;
    } else {
        tokio::fs::remove_file(path).await?;
    }
    Ok(())
}

/// Copies files into the folder `rel`. Returns how many were copied.
pub async fn add_files(dirs: &Dirs, inst: &Instance, rel: &str, sources: &[String]) -> Result<usize> {
    let dest = resolve(dirs, inst, rel)?;
    tokio::fs::create_dir_all(&dest).await?;
    let mut n = 0;
    for s in sources {
        let src = Path::new(s);
        let name = src.file_name().context("invalid file")?;
        if tokio::fs::metadata(src).await?.is_file() {
            tokio::fs::copy(src, dest.join(name)).await?;
            n += 1;
        }
    }
    Ok(n)
}

/// Opens a folder in the file manager; for a file its folder is shown (selected on Windows).
pub fn reveal(path: &Path) -> Result<()> {
    if cfg!(windows) {
        let mut cmd = std::process::Command::new("explorer");
        if path.is_dir() {
            cmd.arg(path);
        } else {
            cmd.arg(format!("/select,{}", path.display()));
        }
        cmd.spawn()?;
    } else {
        let target = if path.is_dir() { path } else { path.parent().unwrap_or(path) };
        let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        std::process::Command::new(opener).arg(target).spawn()?;
    }
    Ok(())
}
