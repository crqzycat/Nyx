//! Instances of other launchers that can be copied into Nyx: Modrinth App, Prism Launcher, PolyMC,
//! CurseForge and the Minecraft launcher. Nothing is changed in the other launcher, the game folder is copied.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::Serialize;
use serde_json::Value;

use crate::instance::{Instance, Loader};
use crate::paths::Dirs;

#[derive(Serialize, Debug, Clone)]
pub struct ExternalInstance {
    pub name: String,
    pub mc_version: String,
    /// `vanilla`, `fabric`, `quilt`, `forge` or `neoforge`
    pub loader: String,
    pub loader_version: Option<String>,
    /// Folder with mods, saves and so on. Also identifies the instance.
    pub game_dir: String,
}

#[derive(Serialize, Debug, Clone)]
pub struct ExternalLauncher {
    pub name: String,
    pub instances: Vec<ExternalInstance>,
    /// Why there are no instances (not found, unreadable, ...), shown to the user
    pub note: Option<String>,
    /// Found in a folder the user picked (shown even without instances)
    pub custom: bool,
}

fn home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from)
}

/// `%APPDATA%`, `~/Library/Application Support` or `~/.local/share`
fn data_root() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library").join("Application Support"))
    } else {
        home().map(|h| h.join(".local").join("share"))
    }
}

fn ini_value(path: &Path, key: &str) -> Option<String> {
    let prefix = format!("{key}=");
    std::fs::read_to_string(path)
        .ok()?
        .lines()
        .find_map(|l| l.strip_prefix(&prefix).map(|v| v.trim().to_string()))
}

fn game_dir_string(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// Prism Launcher, PolyMC and MultiMC share a format.
fn detect_mmc(root: &Path) -> Vec<ExternalInstance> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(root.join("instances")) else {
        return out;
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        let folder = entry.file_name().to_string_lossy().into_owned();
        if !dir.is_dir() || folder.starts_with('_') || folder.starts_with('.') {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(dir.join("mmc-pack.json")) else {
            continue;
        };
        let Ok(pack) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let (mut mc, mut loader, mut loader_version) = (None, "vanilla", None);
        for c in pack["components"].as_array().into_iter().flatten() {
            let version = c["version"].as_str().map(str::to_string);
            match c["uid"].as_str().unwrap_or("") {
                "net.minecraft" => mc = version,
                "net.fabricmc.fabric-loader" => (loader, loader_version) = ("fabric", version),
                "org.quiltmc.quilt-loader" => (loader, loader_version) = ("quilt", version),
                "net.neoforged" => (loader, loader_version) = ("neoforge", version),
                "net.minecraftforge" => (loader, loader_version) = ("forge", version),
                _ => {}
            }
        }
        let Some(mc_version) = mc else {
            continue;
        };
        let Some(game) = ["minecraft", ".minecraft"].iter().map(|d| dir.join(d)).find(|p| p.is_dir()) else {
            continue;
        };
        out.push(ExternalInstance {
            name: ini_value(&dir.join("instance.cfg"), "name").unwrap_or(folder),
            mc_version,
            loader: loader.to_string(),
            loader_version,
            game_dir: game_dir_string(&game),
        });
    }
    out
}

fn detect_curseforge(root: &Path) -> Vec<ExternalInstance> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else {
        return out;
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        let Ok(text) = std::fs::read_to_string(dir.join("minecraftinstance.json")) else {
            continue;
        };
        let Ok(json) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let Some(mc_version) = json["gameVersion"].as_str().map(str::to_string) else {
            continue;
        };
        // `baseModLoader.name` looks like "forge-47.2.0" or "fabric-0.15.7-1.20.1"
        let (mut loader, mut loader_version) = ("vanilla", None);
        if let Some(name) = json["baseModLoader"]["name"].as_str() {
            let strip_mc = |s: &str| s.strip_suffix(&format!("-{mc_version}")).unwrap_or(s).to_string();
            if let Some(v) = name.strip_prefix("neoforge-") {
                (loader, loader_version) = ("neoforge", Some(strip_mc(v)));
            } else if let Some(v) = name.strip_prefix("forge-") {
                (loader, loader_version) = ("forge", Some(strip_mc(v)));
            } else if let Some(v) = name.strip_prefix("fabric-") {
                (loader, loader_version) = ("fabric", Some(strip_mc(v)));
            } else if let Some(v) = name.strip_prefix("quilt-") {
                (loader, loader_version) = ("quilt", Some(strip_mc(v)));
            }
        }
        let folder = entry.file_name().to_string_lossy().into_owned();
        out.push(ExternalInstance {
            name: json["name"].as_str().map(str::to_string).unwrap_or(folder),
            mc_version,
            loader: loader.to_string(),
            loader_version,
            game_dir: game_dir_string(&dir),
        });
    }
    out
}

/// "1.20.1", "fabric-loader-0.15.7-1.20.1", "1.20.1-forge-47.2.0" or "neoforge-21.1.172"
fn parse_version_id(root: &Path, id: &str) -> Option<(String, String, Option<String>)> {
    for (prefix, loader) in [("fabric-loader-", "fabric"), ("quilt-loader-", "quilt")] {
        if let Some(rest) = id.strip_prefix(prefix) {
            let (loader_version, mc) = rest.rsplit_once('-')?;
            return Some((mc.to_string(), loader.to_string(), Some(loader_version.to_string())));
        }
    }
    if let Some((mc, loader_version)) = id.split_once("-forge-") {
        return Some((mc.to_string(), "forge".to_string(), Some(loader_version.to_string())));
    }
    if let Some(loader_version) = id.strip_prefix("neoforge-") {
        let text = std::fs::read_to_string(root.join("versions").join(id).join(format!("{id}.json"))).ok()?;
        let json: Value = serde_json::from_str(&text).ok()?;
        let mc = json["inheritsFrom"].as_str()?;
        return Some((mc.to_string(), "neoforge".to_string(), Some(loader_version.to_string())));
    }
    if !id.is_empty() && id.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return Some((id.to_string(), "vanilla".to_string(), None));
    }
    None
}

fn detect_vanilla() -> Vec<ExternalInstance> {
    let root = if cfg!(windows) {
        data_root().map(|r| r.join(".minecraft"))
    } else if cfg!(target_os = "macos") {
        data_root().map(|r| r.join("minecraft"))
    } else {
        home().map(|h| h.join(".minecraft"))
    };
    let mut out = Vec::new();
    let Some(root) = root else {
        return out;
    };
    let Ok(text) = std::fs::read_to_string(root.join("launcher_profiles.json")) else {
        return out;
    };
    let Ok(json) = serde_json::from_str::<Value>(&text) else {
        return out;
    };
    for profile in json["profiles"].as_object().into_iter().flat_map(|p| p.values()) {
        let Some(version_id) = profile["lastVersionId"].as_str() else {
            continue;
        };
        let Some((mc_version, loader, loader_version)) = parse_version_id(&root, version_id) else {
            continue;
        };
        let game = profile["gameDir"].as_str().map(PathBuf::from).unwrap_or_else(|| root.clone());
        if !game.is_dir() {
            continue;
        }
        let title = profile["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("Profile");
        out.push(ExternalInstance {
            name: format!("{title} ({version_id})"),
            mc_version,
            loader,
            loader_version,
            game_dir: game_dir_string(&game),
        });
    }
    out
}

fn list_tables(conn: &rusqlite::Connection) -> String {
    conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .and_then(|mut stmt| stmt.query_map([], |r| r.get::<_, String>(0))?.collect::<std::result::Result<Vec<_>, _>>())
        .map(|names| names.join(", "))
        .unwrap_or_default()
}

/// The Modrinth App keeps its profiles in a database.
fn read_modrinth_db(root: &Path, db: &Path) -> Result<Vec<ExternalInstance>> {
    // Work on a copy: the app may be running and holds the file open
    let tmp = std::env::temp_dir().join("nyx-modrinth-app.db");
    std::fs::copy(db, &tmp)?;
    // the write-ahead log holds the newest changes; the -shm index is rebuilt by SQLite and must not be copied
    let _ = std::fs::remove_file(PathBuf::from(format!("{}-shm", tmp.display())));
    let wal_src = PathBuf::from(format!("{}-wal", db.display()));
    let wal_dst = PathBuf::from(format!("{}-wal", tmp.display()));
    if wal_src.is_file() {
        let _ = std::fs::copy(&wal_src, &wal_dst);
    } else {
        let _ = std::fs::remove_file(&wal_dst);
    }
    let result = (|| -> Result<Vec<ExternalInstance>> {
        let conn = rusqlite::Connection::open(&tmp)?;
        let mut stmt = conn
            .prepare("SELECT * FROM profiles")
            .map_err(|e| anyhow::anyhow!("{e} (tables: {})", list_tables(&conn)))?;
        // Look the columns up by name, so a changed layout gives a clear message
        let cols: Vec<String> = stmt.column_names().into_iter().map(|c| c.to_lowercase()).collect();
        let idx = |name: &str| cols.iter().position(|c| c == name);
        let (Some(i_path), Some(i_name), Some(i_version)) = (idx("path"), idx("name"), idx("game_version")) else {
            bail!("unexpected layout of the profiles table (columns: {})", cols.join(", "));
        };
        let (i_loader, i_loader_version) = (idx("mod_loader"), idx("mod_loader_version"));
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(i_path)?,
                r.get::<_, String>(i_name)?,
                r.get::<_, String>(i_version)?,
                i_loader.and_then(|i| r.get::<_, Option<String>>(i).ok().flatten()),
                i_loader_version.and_then(|i| r.get::<_, Option<String>>(i).ok().flatten()),
            ))
        })?;
        let mut out = Vec::new();
        let (mut total, mut sample_missing) = (0, None);
        for row in rows {
            let (path, name, mc_version, loader, loader_version) = row?;
            total += 1;
            let dir = root.join("profiles").join(&path);
            if !dir.is_dir() && sample_missing.is_none() {
                sample_missing = Some(dir.display().to_string());
            }
            let loader = loader.filter(|l| !l.is_empty()).unwrap_or_else(|| "vanilla".to_string()).to_lowercase();
            if !dir.is_dir() || !["vanilla", "fabric", "quilt", "forge", "neoforge"].contains(&loader.as_str()) {
                continue;
            }
            out.push(ExternalInstance {
                name,
                mc_version,
                loader,
                loader_version: loader_version.filter(|v| !v.is_empty()),
                game_dir: game_dir_string(&dir),
            });
        }
        if out.is_empty() {
            match (total, sample_missing) {
                (0, _) => bail!("the database contains no profiles"),
                (n, Some(missing)) => bail!("{n} profile(s) in the database, but their folders are missing (looked for {missing})"),
                (n, None) => bail!("{n} profile(s) in the database, but none uses a supported mod loader"),
            }
        }
        Ok(out)
    })();
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(PathBuf::from(format!("{}{suffix}", tmp.display())));
    }
    result.map_err(|e| e.context("could not read the Modrinth App database"))
}

/// Older Modrinth App versions wrote a `profile.json` into every profile folder.
fn read_modrinth_profile_jsons(root: &Path) -> Vec<ExternalInstance> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(root.join("profiles")) else {
        return out;
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        let Ok(text) = std::fs::read_to_string(dir.join("profile.json")) else {
            continue;
        };
        let Ok(json) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let meta = &json["metadata"];
        let Some(mc_version) = meta["game_version"].as_str().map(str::to_string) else {
            continue;
        };
        let loader = meta["loader"].as_str().unwrap_or("vanilla").to_lowercase();
        if !["vanilla", "fabric", "quilt", "forge", "neoforge"].contains(&loader.as_str()) {
            continue;
        }
        // the loader version is a string or an object with an `id`
        let loader_version = match &meta["loader_version"] {
            Value::String(v) => Some(v.clone()),
            Value::Object(o) => o.get("id").and_then(|v| v.as_str()).map(str::to_string),
            _ => None,
        };
        let folder = entry.file_name().to_string_lossy().into_owned();
        out.push(ExternalInstance {
            name: meta["name"].as_str().map(str::to_string).unwrap_or(folder),
            mc_version,
            loader,
            loader_version,
            game_dir: game_dir_string(&dir),
        });
    }
    out
}

/// Reads one Modrinth App data folder. The note says what is wrong when nothing was found.
fn read_modrinth_root(root: &Path) -> (Vec<ExternalInstance>, Option<String>) {
    let db = root.join("app.db");
    let mut note = None;
    if db.is_file() {
        match read_modrinth_db(root, &db) {
            Ok(list) if !list.is_empty() => return (list, None),
            Ok(_) => {}
            Err(e) => note = Some(format!("{e:#}")),
        }
    }
    let list = read_modrinth_profile_jsons(root);
    if !list.is_empty() {
        return (list, None);
    }
    (Vec::new(), note.or_else(|| Some("No profiles found in this folder.".to_string())))
}

fn detect_modrinth_app() -> ExternalLauncher {
    let mut bases = Vec::new();
    if let Some(d) = data_root() {
        bases.push(d);
    }
    if cfg!(windows) {
        if let Some(l) = std::env::var_os("LOCALAPPDATA") {
            bases.push(PathBuf::from(l));
        }
    }
    let candidates: Vec<PathBuf> = bases
        .iter()
        .flat_map(|b| ["ModrinthApp", "com.modrinth.theseus", "Modrinth App"].map(|n| b.join(n)))
        .collect();

    let mut note = None;
    for root in candidates.iter().filter(|r| r.is_dir()) {
        let (instances, why) = read_modrinth_root(root);
        if !instances.is_empty() {
            return ExternalLauncher { name: "Modrinth App".into(), instances, note: None, custom: false };
        }
        note = why.map(|w| format!("{w} ({})", root.display()));
    }
    let note = note.unwrap_or_else(|| {
        let looked: Vec<String> = candidates.iter().map(|c| c.display().to_string()).collect();
        format!("Not found. Looked in: {}", looked.join(", "))
    });
    ExternalLauncher { name: "Modrinth App".into(), instances: Vec::new(), note: Some(note), custom: false }
}

/// A folder the user picked: it can be the data folder of any of the supported launchers.
fn detect_folder(path: &Path) -> Vec<ExternalLauncher> {
    let label = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string());
    let mut out = Vec::new();
    if path.join("app.db").is_file() || path.join("profiles").is_dir() {
        let (instances, note) = read_modrinth_root(path);
        out.push(ExternalLauncher { name: format!("Modrinth App ({label})"), instances, note, custom: true });
    }
    let mut mmc = detect_mmc(path);
    if mmc.is_empty() && label == "instances" {
        if let Some(parent) = path.parent() {
            mmc = detect_mmc(parent);
        }
    }
    if !mmc.is_empty() {
        out.push(ExternalLauncher { name: format!("Prism / MultiMC ({label})"), instances: mmc, note: None, custom: true });
    }
    let curse = detect_curseforge(path);
    if !curse.is_empty() {
        out.push(ExternalLauncher { name: format!("CurseForge ({label})"), instances: curse, note: None, custom: true });
    }
    if out.is_empty() {
        out.push(ExternalLauncher {
            name: label,
            instances: Vec::new(),
            note: Some("No supported launcher data found in this folder.".to_string()),
            custom: true,
        });
    }
    out
}

/// Looks for other launchers on this computer, plus the folders the user picked
/// (blocking, call it from a blocking thread).
pub fn detect(extra: &[PathBuf]) -> Vec<ExternalLauncher> {
    let mut found = vec![detect_modrinth_app()];
    let mut add = |name: &str, instances: Vec<ExternalInstance>| {
        if !instances.is_empty() {
            found.push(ExternalLauncher { name: name.to_string(), instances, note: None, custom: false });
        }
    };
    if let Some(root) = data_root() {
        add("Prism Launcher", detect_mmc(&root.join("PrismLauncher")));
        add("PolyMC", detect_mmc(&root.join("PolyMC")));
    }
    if let Some(h) = home() {
        add("CurseForge", detect_curseforge(&h.join("curseforge").join("minecraft").join("Instances")));
    }
    add("Minecraft Launcher", detect_vanilla());
    for folder in extra {
        found.extend(detect_folder(folder));
    }
    found
}

/// Top level entries that are not part of an instance (logs, caches, the launcher's own files).
const SKIP: [&str; 19] = [
    "logs", "crash-reports", "versions", "libraries", "assets", "runtime", "webcache", "webcache2", "cache",
    "shadercache", ".fabric", "launcher_profiles.json", "launcher_profiles_microsoft_store.json",
    "launcher_accounts.json", "launcher_accounts_microsoft_store.json", "launcher_settings.json",
    "launcher_ui_state.json", "usercache.json", "launcher_log.txt",
];

fn copy_game_dir(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if SKIP.contains(&name.as_str()) {
            continue;
        }
        copy_all(&entry.path(), &dst.join(&name))?;
    }
    Ok(())
}

fn copy_all(src: &Path, dst: &Path) -> Result<()> {
    if src.is_dir() {
        std::fs::create_dir_all(dst)?;
        for entry in std::fs::read_dir(src)? {
            let entry = entry?;
            copy_all(&entry.path(), &dst.join(entry.file_name()))?;
        }
    } else {
        std::fs::copy(src, dst)?;
    }
    Ok(())
}

/// Copies an instance of another launcher into a new Nyx instance. The original stays untouched.
pub async fn import(dirs: &Dirs, launcher: &str, game_dir: &str, extra: Vec<PathBuf>) -> Result<Instance> {
    // Only instances that detection finds can be imported
    let found = tokio::task::spawn_blocking(move || detect(&extra)).await?;
    let ext = found
        .into_iter()
        .filter(|l| l.name == launcher)
        .flat_map(|l| l.instances)
        .find(|i| i.game_dir == game_dir)
        .context("this instance was not found any more")?;

    let loader = Loader::parse(&ext.loader);
    if loader != Loader::Vanilla && ext.loader_version.is_none() {
        bail!("the mod loader version of this instance is unknown");
    }
    let name: String = ext.name.chars().take(40).collect();
    let mut instance = Instance::create(dirs, &name, &ext.mc_version, loader).await?;
    instance.loader_version = if loader == Loader::Vanilla { None } else { ext.loader_version.clone() };
    instance.save(dirs).await?;

    let src = PathBuf::from(&ext.game_dir);
    let dst = instance.game_dir(dirs);
    let copied = tokio::task::spawn_blocking(move || copy_game_dir(&src, &dst)).await?;
    if let Err(e) = copied {
        let _ = Instance::delete(dirs, &instance.id).await;
        return Err(e);
    }
    Ok(instance)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads a real Modrinth App folder and prints what Nyx finds there.
    ///
    /// `cargo test -p nyx-core modrinth_folder -- --ignored --nocapture`
    ///
    /// Another folder: set the environment variable `NYX_TEST_MODRINTH_DIR`.
    #[test]
    #[ignore]
    fn modrinth_folder() {
        let dir = std::env::var("NYX_TEST_MODRINTH_DIR")
            .unwrap_or_else(|_| r"C:\Users\crqzycat\AppData\Roaming\ModrinthApp".to_string());
        let (instances, note) = read_modrinth_root(Path::new(&dir));
        println!("folder: {dir}");
        println!("note: {note:?}");
        for i in &instances {
            println!("{} | {} | {} {:?} | {}", i.name, i.mc_version, i.loader, i.loader_version, i.game_dir);
        }
        assert!(!instances.is_empty(), "no instances found: {note:?}");
    }

    /// Everything the import dialog would show.
    ///
    /// `cargo test -p nyx-core all_launchers -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn all_launchers() {
        for l in detect(&[]) {
            println!("{} ({} instances) note: {:?}", l.name, l.instances.len(), l.note);
            for i in &l.instances {
                println!("   {} | {} | {} {:?}", i.name, i.mc_version, i.loader, i.loader_version);
            }
        }
    }
}
