//! Instances of other launchers that can be copied into Nyx: the Minecraft launcher, Modrinth App,
//! CurseForge, Prism Launcher, PolyMC, MultiMC, NoRisk Client, OneClient and Lunar Client.
//! Nothing is changed in the other launcher, the game folder is copied.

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

/// The folder of the Minecraft launcher (also the game folder of Lunar Client).
fn minecraft_root() -> Option<PathBuf> {
    if cfg!(windows) {
        data_root().map(|r| r.join(".minecraft"))
    } else if cfg!(target_os = "macos") {
        data_root().map(|r| r.join("minecraft"))
    } else {
        home().map(|h| h.join(".minecraft"))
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

/// Loader names of other launchers ("Fabric", "neo_forge", ...) as Nyx writes them. `None` = not supported.
fn normalize_loader(s: &str) -> Option<&'static str> {
    match s.trim().to_lowercase().replace(['_', '-', ' '], "").as_str() {
        "" | "vanilla" | "none" => Some("vanilla"),
        "fabric" => Some("fabric"),
        "quilt" => Some("quilt"),
        "forge" => Some("forge"),
        "neoforge" | "neo" => Some("neoforge"),
        _ => None,
    }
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

/// Places where MultiMC can be: it is portable on Windows, so there is no fixed folder.
fn multimc_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(r) = data_root() {
        roots.push(r.join("multimc"));
        roots.push(r.join("MultiMC"));
    }
    if let Some(h) = home() {
        for d in ["MultiMC", "Downloads/MultiMC", "Desktop/MultiMC", "Documents/MultiMC", "Applications/MultiMC"] {
            roots.push(h.join(d));
        }
    }
    if cfg!(windows) {
        roots.push(PathBuf::from(r"C:\MultiMC"));
    }
    roots
}

/// Instances of all folders, each game folder only once (Windows ignores the case of folder names).
fn detect_mmc_roots(roots: &[PathBuf]) -> Vec<ExternalInstance> {
    let mut out: Vec<ExternalInstance> = Vec::new();
    for root in roots {
        for i in detect_mmc(root) {
            if !out.iter().any(|o| o.game_dir.eq_ignore_ascii_case(&i.game_dir)) {
                out.push(i);
            }
        }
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

/// The Modrinth App stores `latest` or `stable` (not a real version) when the player left the loader
/// version on automatic; Forge versions may carry the Minecraft version in front (`1.20.1-47.2.0`).
/// `None` means "pick the newest one at the first launch", which Nyx does for every loader.
fn clean_loader_version(loader: &str, mc_version: &str, raw: Option<String>) -> Option<String> {
    let v = raw?.trim().to_string();
    if v.is_empty() || v.eq_ignore_ascii_case("latest") || v.eq_ignore_ascii_case("stable") {
        return None;
    }
    if loader == "forge" {
        if let Some(rest) = v.strip_prefix(&format!("{mc_version}-")) {
            return Some(rest.to_string());
        }
    }
    Some(v)
}

/// A copy of a database for reading. Every call gets its own file, so two reads at the same time
/// (the import dialog and the instance dialog both look for launchers) do not overwrite each other.
fn temp_db_copy(name: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!("nyx-{}-{n}-{name}", std::process::id()))
}

/// The Modrinth App keeps its profiles in a database. Since the switch to `instances` the Minecraft
/// version and the loader are no longer in the instance row: they are in the applied content set.
fn read_modrinth_db(root: &Path, db: &Path) -> Result<Vec<ExternalInstance>> {
    // Work on a copy: the app may be running and holds the file open
    let tmp = temp_db_copy("modrinth-app.db");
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
        let has_table = |name: &str| {
            conn.query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1", [name], |_| Ok(()))
                .is_ok()
        };
        // The profile folders normally live in `<root>/profiles`; a custom app directory moves them
        let mut bases = vec![root.join("profiles"), root.join("instances")];
        if let Ok(Some(custom)) =
            conn.query_row("SELECT custom_dir FROM settings LIMIT 1", [], |r| r.get::<_, Option<String>>(0))
        {
            let custom = custom.trim().to_string();
            if !custom.is_empty() {
                bases.push(PathBuf::from(&custom).join("profiles"));
                bases.push(PathBuf::from(&custom).join("instances"));
                bases.push(PathBuf::from(&custom));
            }
        }
        // Newer app: `instances` plus the applied content set, which holds the version and the loader.
        // An instance without an applied set gets NULL there and is skipped below.
        // Older app: one `profiles` table with everything in it.
        let (table, sql) = if has_table("instances") && has_table("instance_content_sets") {
            (
                "instances",
                "SELECT i.path AS path, i.name AS name, s.game_version AS game_version, \
                 s.loader AS mod_loader, s.loader_version AS mod_loader_version \
                 FROM instances i LEFT JOIN instance_content_sets s \
                 ON s.id = i.applied_content_set_id AND s.instance_id = i.id"
                    .to_string(),
            )
        } else {
            let table = if has_table("profiles") { "profiles" } else { "instances" };
            (table, format!("SELECT * FROM {table}"))
        };
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| anyhow::anyhow!("{e} (tables: {})", list_tables(&conn)))?;
        // Look the columns up by name, so a changed layout gives a clear message
        let cols: Vec<String> = stmt.column_names().into_iter().map(|c| c.to_lowercase()).collect();
        let find = |names: &[&str]| names.iter().find_map(|n| cols.iter().position(|c| c.as_str() == *n));
        let i_path = find(&["path", "slug", "folder", "folder_name", "directory", "dir", "relative_path", "instance_path", "id"]);
        let i_name = find(&["name", "display_name", "title"]);
        let i_version = find(&["game_version", "minecraft_version", "mc_version"]);
        let (Some(i_path), Some(i_name), Some(i_version)) = (i_path, i_name, i_version) else {
            bail!("unexpected layout of the {table} table (columns: {})", cols.join(", "));
        };
        let i_loader = find(&["mod_loader", "loader", "modloader", "loader_type"]);
        let i_loader_version = find(&["mod_loader_version", "loader_version", "modloader_version"]);
        if i_loader.is_none() && table != "profiles" {
            // Without a loader column every instance would be imported as Vanilla, which would be wrong
            bail!("the {table} table has no mod loader column (columns: {})", cols.join(", "));
        }
        // NULL or odd column types are allowed: one strange row must not hide all the others
        let rows = stmt.query_map([], |r| {
            Ok((
                cell_text(r, i_path),
                cell_text(r, i_name),
                cell_text(r, i_version),
                i_loader.and_then(|i| cell_text(r, i)),
                i_loader_version.and_then(|i| cell_text(r, i)),
            ))
        })?;
        let mut out = Vec::new();
        let (mut total, mut sample_missing) = (0, None);
        for row in rows {
            let (Some(path), Some(name), Some(mc_version), loader, loader_version) = row? else {
                continue;
            };
            total += 1;
            let dir = bases
                .iter()
                .map(|b| b.join(&path))
                .find(|d| d.is_dir())
                .unwrap_or_else(|| root.join("profiles").join(&path));
            if !dir.is_dir() && sample_missing.is_none() {
                sample_missing = Some(dir.display().to_string());
            }
            // no loader means Vanilla; the names of the app and of other launchers are all mapped here
            let Some(loader) = normalize_loader(loader.as_deref().unwrap_or("vanilla")) else {
                continue;
            };
            if !dir.is_dir() {
                continue;
            }
            let loader_version = clean_loader_version(loader, &mc_version, loader_version);
            out.push(ExternalInstance {
                name,
                mc_version,
                loader: loader.to_string(),
                loader_version,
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
        let loader_version = clean_loader_version(&loader, &mc_version, loader_version);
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
    let fallback = if db.is_file() { "No profiles found in this folder." } else { "No app.db in this folder." };
    (Vec::new(), note.or_else(|| Some(fallback.to_string())))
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
    if cfg!(target_os = "linux") {
        // A moved data folder (XDG_DATA_HOME) and the Flatpak version of the app
        if let Some(x) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            bases.push(PathBuf::from(x));
        }
        if let Some(h) = home() {
            bases.push(h.join(".var").join("app").join("com.modrinth.ModrinthApp").join("data"));
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    for b in &bases {
        for n in ["ModrinthApp", "com.modrinth.theseus", "Modrinth App"] {
            let c = b.join(n);
            if !candidates.contains(&c) {
                candidates.push(c);
            }
        }
    }

    let mut notes: Vec<String> = Vec::new();
    for root in candidates.iter().filter(|r| r.is_dir()) {
        let (instances, why) = read_modrinth_root(root);
        if !instances.is_empty() {
            return ExternalLauncher { name: "Modrinth App".into(), instances, note: None, custom: false };
        }
        // every folder keeps its own reason, so the useful one is not hidden by an unrelated folder
        if let Some(w) = why {
            notes.push(format!("{w} ({})", root.display()));
        }
    }
    let note = if notes.is_empty() {
        let looked: Vec<String> = candidates.iter().map(|c| c.display().to_string()).collect();
        format!("Not found. Looked in: {}", looked.join(", "))
    } else {
        notes.join(" | ")
    };
    ExternalLauncher { name: "Modrinth App".into(), instances: Vec::new(), note: Some(note), custom: false }
}

// ---------------------------------------------------------------------------------------------
// NoRisk Client
// ---------------------------------------------------------------------------------------------

/// Data folders of the NoRisk Client launcher (`gg.norisk.client` in the user's data folder).
fn norisk_roots() -> Vec<PathBuf> {
    data_root().map(|d| vec![d.join("gg.norisk.client"), d.join("NoRiskClient")]).unwrap_or_default()
}

/// `profiles.json` is a list of profiles; the profile folder is `profiles/<path>` (or `instances/<id>`).
fn read_norisk_root(root: &Path) -> Vec<ExternalInstance> {
    let mut out = Vec::new();
    let Ok(text) = std::fs::read_to_string(root.join("profiles.json")) else {
        return out;
    };
    let Ok(json) = serde_json::from_str::<Value>(&text) else {
        return out;
    };
    let list: Vec<&Value> = match &json {
        Value::Array(a) => a.iter().collect(),
        Value::Object(o) => match o.get("profiles") {
            Some(Value::Array(a)) => a.iter().collect(),
            Some(Value::Object(m)) => m.values().collect(),
            _ => o.values().filter(|v| v.is_object()).collect(),
        },
        _ => Vec::new(),
    };
    for p in list {
        let Some(mc_version) = p["game_version"].as_str().filter(|v| !v.is_empty()).map(str::to_string) else {
            continue;
        };
        let Some(loader) = normalize_loader(p["loader"].as_str().unwrap_or("vanilla")) else {
            continue;
        };
        let name = p["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("NoRisk profile").to_string();
        let path = p["path"].as_str().filter(|n| !n.is_empty());
        let id = p["id"].as_str().filter(|n| !n.is_empty());
        let mut candidates = Vec::new();
        if let Some(path) = path {
            candidates.push(root.join("profiles").join(path));
        }
        if let Some(id) = id {
            candidates.push(root.join("instances").join(id));
        }
        if let Some(path) = path {
            candidates.push(root.join("instances").join(path));
        }
        let Some(dir) = candidates.into_iter().find(|d| d.is_dir()) else {
            continue;
        };
        // the loader version, or the one the user pinned in the profile settings
        let settings = &p["settings"];
        let pinned = settings["use_overwrite_loader_version"].as_bool().unwrap_or(false);
        let loader_version = p["loader_version"]
            .as_str()
            .filter(|v| !v.is_empty())
            .or_else(|| if pinned { settings["overwrite_loader_version"].as_str().filter(|v| !v.is_empty()) } else { None })
            .map(str::to_string);
        out.push(ExternalInstance { name, mc_version, loader: loader.to_string(), loader_version, game_dir: game_dir_string(&dir) });
    }
    out
}

fn detect_norisk() -> Option<ExternalLauncher> {
    let mut note = None;
    for root in norisk_roots().iter().filter(|r| r.is_dir()) {
        let instances = read_norisk_root(root);
        if !instances.is_empty() {
            return Some(ExternalLauncher { name: "NoRisk Client".into(), instances, note: None, custom: false });
        }
        note = Some(if root.join("profiles.json").is_file() {
            format!("No profile with a game folder found ({})", root.display())
        } else {
            format!("No profiles.json found ({})", root.display())
        });
    }
    note.map(|n| ExternalLauncher { name: "NoRisk Client".into(), instances: Vec::new(), note: Some(n), custom: false })
}

// ---------------------------------------------------------------------------------------------
// OneClient (Polyfrost OneLauncher)
// ---------------------------------------------------------------------------------------------

/// Data folders of OneClient: `Polyfrost/OneClient` in the user's data folder.
fn oneclient_roots() -> Vec<PathBuf> {
    data_root().map(|d| vec![d.join("Polyfrost").join("OneClient")]).unwrap_or_default()
}

/// A text for any kind of database cell.
fn cell_text(r: &rusqlite::Row, i: usize) -> Option<String> {
    use rusqlite::types::ValueRef;
    match r.get_ref(i).ok()? {
        ValueRef::Text(t) => Some(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Integer(n) => Some(n.to_string()),
        ValueRef::Real(f) => Some(f.to_string()),
        _ => None,
    }
}

/// OneClient keeps its clusters in a SQLite database. The layout is not documented, so the table and the
/// columns are looked up by name; if they do not fit, the error lists what the database really contains.
fn read_oneclient_db(root: &Path, db: &Path) -> Result<Vec<ExternalInstance>> {
    // Work on a copy: the launcher may be running and holds the file open
    let tmp = temp_db_copy("oneclient.db");
    std::fs::copy(db, &tmp)?;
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
        let tables = list_tables(&conn);
        let names: Vec<&str> = tables.split(", ").filter(|t| !t.is_empty()).collect();
        let skip = ["bundle", "choice", "override", "package", "mod", "migration"];
        let table = names
            .iter()
            .find(|t| t.eq_ignore_ascii_case("clusters"))
            .or_else(|| names.iter().find(|t| t.to_lowercase().contains("cluster") && !skip.iter().any(|s| t.to_lowercase().contains(s))))
            .with_context(|| format!("no table of clusters (tables: {tables})"))?;
        let mut stmt = conn.prepare(&format!("SELECT * FROM \"{}\"", table.replace('"', "")))?;
        let cols: Vec<String> = stmt.column_names().into_iter().map(|c| c.to_lowercase()).collect();
        let find = |wanted: &[&str]| wanted.iter().find_map(|n| cols.iter().position(|c| c == n));
        let i_version = find(&["mc_version", "game_version", "minecraft_version", "version"]);
        let i_loader = find(&["mc_loader", "loader", "mod_loader", "loader_type"]);
        let i_loader_version = find(&["mc_loader_version", "loader_version", "mod_loader_version"]);
        let i_folder = find(&["folder_name", "folder", "path", "dir", "directory"]);
        let i_name = find(&["name", "title", "display_name"]);
        let Some(i_version) = i_version else {
            bail!("unexpected layout of the {table} table (columns: {})", cols.join(", "));
        };
        if i_folder.is_none() && i_name.is_none() {
            bail!("the {table} table has no folder or name column (columns: {})", cols.join(", "));
        }
        let mut rows = stmt.query([])?;
        let mut out = Vec::new();
        let (mut total, mut sample_missing) = (0, None);
        while let Some(r) = rows.next()? {
            total += 1;
            let Some(mc_version) = cell_text(r, i_version).filter(|v| !v.is_empty()) else {
                continue;
            };
            let name = i_name.and_then(|i| cell_text(r, i)).filter(|n| !n.is_empty());
            let folder = i_folder.and_then(|i| cell_text(r, i)).filter(|f| !f.is_empty());
            let Some(dir) = [folder.as_deref(), name.as_deref()]
                .into_iter()
                .flatten()
                .map(|f| root.join("clusters").join(f))
                .find(|d| d.is_dir())
            else {
                if sample_missing.is_none() {
                    sample_missing = folder.clone().or_else(|| name.clone());
                }
                continue;
            };
            let loader = match i_loader.and_then(|i| cell_text(r, i)) {
                Some(l) => match normalize_loader(&l) {
                    Some(l) => l,
                    None => continue,
                },
                None => "vanilla",
            };
            out.push(ExternalInstance {
                name: name.or(folder).unwrap_or_else(|| "OneClient cluster".to_string()),
                mc_version,
                loader: loader.to_string(),
                loader_version: i_loader_version.and_then(|i| cell_text(r, i)).filter(|v| !v.is_empty()),
                game_dir: game_dir_string(&dir),
            });
        }
        if out.is_empty() {
            match (total, sample_missing) {
                (0, _) => bail!("the {table} table is empty"),
                (n, Some(missing)) => bail!("{n} cluster(s) in the database, but their folders are missing (looked for clusters/{missing})"),
                (n, None) => bail!("{n} cluster(s) in the database, but none uses a supported mod loader (columns: {})", cols.join(", ")),
            }
        }
        Ok(out)
    })();
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(PathBuf::from(format!("{}{suffix}", tmp.display())));
    }
    result.map_err(|e| e.context("could not read the OneClient database"))
}

/// Reads one OneClient data folder. The note says what is wrong when nothing was found.
fn read_oneclient_root(root: &Path) -> (Vec<ExternalInstance>, Option<String>) {
    let mut dbs: Vec<PathBuf> = std::fs::read_dir(root)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "db" || x == "sqlite" || x == "sqlite3"))
                .collect()
        })
        .unwrap_or_default();
    dbs.sort();
    let mut notes = Vec::new();
    for db in &dbs {
        match read_oneclient_db(root, db) {
            Ok(list) if !list.is_empty() => return (list, None),
            Ok(_) => {}
            Err(e) => notes.push(format!("{}: {e:#}", db.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())),
        }
    }
    let why = if dbs.is_empty() { "No database found in this folder.".to_string() } else { notes.join("; ") };
    (Vec::new(), Some(format!("{why} Tip: export the cluster in OneClient (cluster settings > Export, \"Compatibility\") and import the .mrpack file.")))
}

fn detect_oneclient() -> Option<ExternalLauncher> {
    let mut note = None;
    for root in oneclient_roots().iter().filter(|r| r.is_dir()) {
        let (instances, why) = read_oneclient_root(root);
        if !instances.is_empty() {
            return Some(ExternalLauncher { name: "OneClient".into(), instances, note: None, custom: false });
        }
        note = why.map(|w| format!("{w} ({})", root.display()));
    }
    note.map(|n| ExternalLauncher { name: "OneClient".into(), instances: Vec::new(), note: Some(n), custom: false })
}

// ---------------------------------------------------------------------------------------------
// Lunar Client
// ---------------------------------------------------------------------------------------------

/// Lunar names its versions "1.8", "1.21" and so on; these are the Minecraft versions behind the old ones.
fn lunar_mc_version(v: &str) -> String {
    match v {
        "1.8" => "1.8.9",
        "1.12" => "1.12.2",
        "1.16" => "1.16.5",
        "1.17" => "1.17.1",
        "1.18" => "1.18.2",
        other => other,
    }
    .to_string()
}

/// Lunar Client plays in the normal Minecraft folder (worlds, options, server list). Its own mods and
/// settings stay in `.lunarclient` and cannot be used elsewhere. One entry: the version played last.
fn detect_lunar_at(lunar: &Path, game: &Path) -> Vec<ExternalInstance> {
    let Ok(entries) = std::fs::read_dir(lunar.join("profiles").join("lunar")) else {
        return Vec::new();
    };
    let newest = entries
        .flatten()
        .filter(|e| e.path().is_dir() && e.file_name().to_string_lossy().starts_with(|c: char| c.is_ascii_digit()))
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok());
    let Some(newest) = newest else {
        return Vec::new();
    };
    if !game.is_dir() {
        return Vec::new();
    }
    let version = newest.file_name().to_string_lossy().into_owned();
    vec![ExternalInstance {
        name: format!("Lunar Client {version}"),
        mc_version: lunar_mc_version(&version),
        loader: "vanilla".to_string(),
        loader_version: None,
        game_dir: game_dir_string(game),
    }]
}

fn detect_lunar() -> Vec<ExternalInstance> {
    match (home(), minecraft_root()) {
        (Some(h), Some(game)) => detect_lunar_at(&h.join(".lunarclient"), &game),
        _ => Vec::new(),
    }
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
    // NoRisk Client: the folder with profiles.json, or the folder above it
    let norisk = [path.to_path_buf(), path.join("gg.norisk.client")]
        .into_iter()
        .map(|p| read_norisk_root(&p))
        .find(|l| !l.is_empty());
    if let Some(instances) = norisk {
        out.push(ExternalLauncher { name: format!("NoRisk Client ({label})"), instances, note: None, custom: true });
    }
    // OneClient: the folder with the clusters, or the Polyfrost folder above it
    let one_root = [path.to_path_buf(), path.join("OneClient"), path.join("Polyfrost").join("OneClient")]
        .into_iter()
        .find(|p| p.join("clusters").is_dir());
    if let Some(root) = one_root {
        let (instances, note) = read_oneclient_root(&root);
        out.push(ExternalLauncher { name: format!("OneClient ({label})"), instances, note, custom: true });
    }
    // Lunar Client: the .lunarclient folder
    if path.join("profiles").join("lunar").is_dir() {
        if let Some(game) = minecraft_root() {
            let lunar = detect_lunar_at(path, &game);
            if !lunar.is_empty() {
                out.push(ExternalLauncher { name: format!("Lunar Client ({label})"), instances: lunar, note: None, custom: true });
            }
        }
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
        let mut prism = vec![root.join("PrismLauncher")];
        if let Some(h) = home() {
            // Flatpak keeps the data of Prism Launcher in its own folder
            prism.push(h.join(".var").join("app").join("org.prismlauncher.PrismLauncher").join("data").join("PrismLauncher"));
        }
        add("Prism Launcher", detect_mmc_roots(&prism));
        add("PolyMC", detect_mmc(&root.join("PolyMC")));
    }
    add("MultiMC", detect_mmc_roots(&multimc_roots()));
    if let Some(h) = home() {
        add("CurseForge", detect_curseforge(&h.join("curseforge").join("minecraft").join("Instances")));
    }
    add("Minecraft Launcher", detect_vanilla());
    found.extend(detect_norisk());
    found.extend(detect_oneclient());
    {
        let lunar = detect_lunar();
        if !lunar.is_empty() {
            found.push(ExternalLauncher { name: "Lunar Client".to_string(), instances: lunar, note: None, custom: false });
        }
    }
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

    // An unknown loader version is fine: Nyx pins the newest one at the first launch
    let loader = Loader::parse(&ext.loader);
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

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nyx-launchers-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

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

    #[test]
    fn modrinth_loader_versions() {
        let c = |l: &str, mc: &str, v: &str| clean_loader_version(l, mc, Some(v.to_string()));
        assert_eq!(c("fabric", "1.21.1", "latest"), None);
        assert_eq!(c("fabric", "1.21.1", "Stable"), None);
        assert_eq!(c("fabric", "1.21.1", " "), None);
        assert_eq!(c("fabric", "1.21.1", "0.16.5").as_deref(), Some("0.16.5"));
        assert_eq!(c("forge", "1.20.1", "1.20.1-47.2.0").as_deref(), Some("47.2.0"));
        assert_eq!(c("forge", "1.20.1", "47.2.0").as_deref(), Some("47.2.0"));
        assert_eq!(clean_loader_version("fabric", "1.21.1", None), None);
    }

    #[test]
    fn modrinth_app_database() {
        let root = temp("modrinth-db");
        for p in ["Auto", "Pinned", "Plain"] {
            std::fs::create_dir_all(root.join("profiles").join(p)).unwrap();
        }
        let conn = rusqlite::Connection::open(root.join("app.db")).unwrap();
        conn.execute_batch(
            "CREATE TABLE profiles (path TEXT, name TEXT, game_version TEXT, mod_loader TEXT, mod_loader_version TEXT);
             INSERT INTO profiles VALUES ('Auto', 'Auto pack', '1.21.1', 'fabric', 'stable');
             INSERT INTO profiles VALUES ('Pinned', 'Pinned pack', '1.20.1', 'forge', '1.20.1-47.2.0');
             INSERT INTO profiles VALUES ('Plain', 'Plain', '1.21.1', 'vanilla', NULL);
             INSERT INTO profiles VALUES ('Gone', 'Folder missing', '1.21.1', 'fabric', '0.16.5');",
        )
        .unwrap();
        drop(conn);
        let (list, note) = read_modrinth_root(&root);
        assert!(note.is_none(), "{note:?}");
        assert_eq!(list.len(), 3);
        let by = |n: &str| list.iter().find(|i| i.name == n).unwrap();
        assert_eq!(by("Auto pack").loader_version, None);
        assert_eq!(by("Pinned pack").loader_version.as_deref(), Some("47.2.0"));
        assert_eq!(by("Plain").loader, "vanilla");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn loader_names() {
        assert_eq!(normalize_loader("NeoForge"), Some("neoforge"));
        assert_eq!(normalize_loader("neo_forge"), Some("neoforge"));
        assert_eq!(normalize_loader("Fabric"), Some("fabric"));
        assert_eq!(normalize_loader(""), Some("vanilla"));
        assert_eq!(normalize_loader("liteloader"), None);
    }

    #[test]
    fn norisk_profiles_list_and_object() {
        let root = temp("norisk");
        std::fs::create_dir_all(root.join("profiles").join("My Pack")).unwrap();
        std::fs::create_dir_all(root.join("profiles").join("group").join("Vanilla")).unwrap();
        let list = r#"[
            {"id":"a","name":"My Pack","path":"My Pack","game_version":"1.21.1","loader":"fabric","loader_version":"0.16.5"},
            {"id":"b","name":"Plain","path":"group/Vanilla","game_version":"1.20.4","loader":"vanilla"},
            {"id":"c","name":"Gone","path":"Missing","game_version":"1.20.4","loader":"fabric"},
            {"id":"d","name":"Odd","path":"My Pack","game_version":"1.8.9","loader":"liteloader"}
        ]"#;
        std::fs::write(root.join("profiles.json"), list).unwrap();
        let got = read_norisk_root(&root);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].name, "My Pack");
        assert_eq!((got[0].loader.as_str(), got[0].loader_version.as_deref()), ("fabric", Some("0.16.5")));
        assert_eq!(got[1].loader, "vanilla");
        assert!(got[1].game_dir.ends_with("Vanilla"));

        // the same data as an object with a "profiles" map; the pinned loader version is used
        let object = r#"{"profiles":{"a":{"id":"a","name":"Pinned","path":"My Pack","game_version":"1.21.1","loader":"neoforge",
            "settings":{"use_overwrite_loader_version":true,"overwrite_loader_version":"21.1.172"}}}}"#;
        std::fs::write(root.join("profiles.json"), object).unwrap();
        let got = read_norisk_root(&root);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].loader_version.as_deref(), Some("21.1.172"));

        // a folder the user picked: the parent of gg.norisk.client works as well
        let parent = temp("norisk-parent");
        std::fs::create_dir_all(parent.join("gg.norisk.client").join("profiles").join("My Pack")).unwrap();
        std::fs::write(parent.join("gg.norisk.client").join("profiles.json"), object).unwrap();
        let found = detect_folder(&parent);
        assert!(found.iter().any(|l| l.name.starts_with("NoRisk Client") && l.instances.len() == 1));
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&parent);
    }

    fn oneclient_fixture(name: &str, columns: &str, row: &str) -> PathBuf {
        let root = temp(name);
        std::fs::create_dir_all(root.join("clusters").join("1.21 Fabric")).unwrap();
        let conn = rusqlite::Connection::open(root.join("launcher.db")).unwrap();
        conn.execute_batch(&format!(
            "CREATE TABLE clusters ({columns}); INSERT INTO clusters VALUES ({row}); CREATE TABLE cluster_bundle_choices (a TEXT);"
        ))
        .unwrap();
        root
    }

    #[test]
    fn oneclient_database() {
        let root = oneclient_fixture(
            "oneclient",
            "id INTEGER, folder_name TEXT, mc_version TEXT, mc_loader TEXT, mc_loader_version TEXT",
            "1, '1.21 Fabric', '1.21.1', 'Fabric', '0.16.5'",
        );
        let (list, note) = read_oneclient_root(&root);
        assert!(note.is_none(), "{note:?}");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "1.21 Fabric");
        assert_eq!((list[0].mc_version.as_str(), list[0].loader.as_str()), ("1.21.1", "fabric"));
        assert_eq!(list[0].loader_version.as_deref(), Some("0.16.5"));

        // a layout nobody expected gives a message with the real columns, not a guess
        let odd = oneclient_fixture("oneclient-odd", "id INTEGER, label TEXT", "1, 'x'");
        let (list, note) = read_oneclient_root(&odd);
        assert!(list.is_empty());
        let note = note.unwrap();
        assert!(note.contains("columns: id, label"), "{note}");
        assert!(note.contains("mrpack"));
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&odd);
    }

    #[test]
    fn multimc_is_found_once() {
        let a = temp("mmc-a");
        let inst = a.join("instances").join("Pack");
        std::fs::create_dir_all(inst.join(".minecraft")).unwrap();
        std::fs::write(
            inst.join("mmc-pack.json"),
            r#"{"components":[{"uid":"net.minecraft","version":"1.20.1"},{"uid":"net.fabricmc.fabric-loader","version":"0.15.7"}]}"#,
        )
        .unwrap();
        std::fs::write(inst.join("instance.cfg"), "name=My Pack\n").unwrap();
        let got = detect_mmc_roots(&[a.clone(), a.clone(), a.join("missing")]);
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].name.as_str(), got[0].loader.as_str()), ("My Pack", "fabric"));
        let _ = std::fs::remove_dir_all(&a);
    }

    #[test]
    fn lunar_uses_the_newest_version() {
        let lunar = temp("lunar");
        let game = temp("lunar-game");
        std::fs::create_dir_all(lunar.join("profiles").join("lunar").join("1.8")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::create_dir_all(lunar.join("profiles").join("lunar").join("1.12")).unwrap();
        std::fs::create_dir_all(lunar.join("profiles").join("lunar").join("readme")).unwrap();
        let got = detect_lunar_at(&lunar, &game);
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].name.as_str(), got[0].mc_version.as_str()), ("Lunar Client 1.12", "1.12.2"));
        assert_eq!(lunar_mc_version("1.21"), "1.21");
        assert!(detect_lunar_at(&lunar, &game.join("missing")).is_empty());
        let _ = std::fs::remove_dir_all(&lunar);
        let _ = std::fs::remove_dir_all(&game);
    }

    /// The Modrinth App after the switch to `instances` (no `profiles` table): the version and the loader
    /// are in the applied content set, and an instance without one is left out.
    #[test]
    fn modrinth_instances_with_content_sets() {
        let root = temp("instances");
        for p in ["fabric-pack", "neo-pack", "neo-under", "forge-pack", "plain-pack", "unlinked"] {
            std::fs::create_dir_all(root.join("profiles").join(p)).unwrap();
        }
        let conn = rusqlite::Connection::open(root.join("app.db")).unwrap();
        conn.execute_batch(
            "CREATE TABLE instances (id TEXT NOT NULL, path TEXT NOT NULL, applied_content_set_id TEXT NULL, name TEXT NOT NULL, PRIMARY KEY (id), UNIQUE (path));
             CREATE TABLE instance_content_sets (id TEXT NOT NULL, instance_id TEXT NOT NULL, name TEXT NOT NULL, game_version TEXT NOT NULL, loader TEXT NOT NULL, loader_version TEXT NULL, PRIMARY KEY (id));
             INSERT INTO instances VALUES ('a', 'fabric-pack', 'set-a', 'Fabric Pack');
             INSERT INTO instances VALUES ('b', 'neo-pack', 'set-b', 'Neo Pack');
             INSERT INTO instances VALUES ('c', 'neo-under', 'set-c', 'Neo Underscore');
             INSERT INTO instances VALUES ('d', 'forge-pack', 'set-d', 'Forge Pack');
             INSERT INTO instances VALUES ('e', 'plain-pack', 'set-e', 'Plain');
             INSERT INTO instances VALUES ('f', 'unlinked', NULL, 'Unlinked');
             INSERT INTO instances VALUES ('g', 'gone', 'set-g', 'Gone');
             INSERT INTO instance_content_sets VALUES ('set-a', 'a', 'Default', '1.21.1', 'fabric', '0.16.5');
             INSERT INTO instance_content_sets VALUES ('set-b', 'b', 'Default', '1.21.1', 'neoforge', 'latest');
             INSERT INTO instance_content_sets VALUES ('set-c', 'c', 'Default', '1.21.1', 'neo_forge', '21.1.172');
             INSERT INTO instance_content_sets VALUES ('set-d', 'd', 'Default', '1.20.1', 'forge', '1.20.1-47.2.0');
             INSERT INTO instance_content_sets VALUES ('set-e', 'e', 'Default', '1.21.4', 'vanilla', NULL);
             INSERT INTO instance_content_sets VALUES ('set-g', 'g', 'Default', '1.21.1', 'fabric', '0.16.5');",
        )
        .unwrap();
        drop(conn);

        let (list, note) = read_modrinth_root(&root);
        assert!(note.is_none(), "{note:?}");
        let by = |n: &str| list.iter().find(|i| i.name == n).unwrap_or_else(|| panic!("{n} missing: {list:?}"));
        assert_eq!(list.len(), 5, "{list:?}");
        assert_eq!((by("Fabric Pack").mc_version.as_str(), by("Fabric Pack").loader.as_str()), ("1.21.1", "fabric"));
        assert_eq!(by("Fabric Pack").loader_version.as_deref(), Some("0.16.5"));
        assert_eq!(by("Neo Pack").loader, "neoforge");
        assert_eq!(by("Neo Pack").loader_version, None);
        assert_eq!(by("Neo Underscore").loader, "neoforge");
        assert_eq!(by("Neo Underscore").loader_version.as_deref(), Some("21.1.172"));
        assert_eq!(by("Forge Pack").loader_version.as_deref(), Some("47.2.0"));
        assert_eq!(by("Plain").loader, "vanilla");
        assert!(by("Plain").game_dir.ends_with("plain-pack"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
