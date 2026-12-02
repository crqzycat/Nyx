//! Bedrock Edition on Windows (the GDK build).
//!
//! Bedrock has one data folder per Windows user: `%appdata%\Minecraft Bedrock\Users` holds a `Shared` folder and one
//! folder per signed-in account, each with `games\com.mojang` inside (worlds, packs, settings).
//! A Nyx Bedrock instance is a separate copy of that `Users` folder:
//!   * all instance folders live in `%appdata%\Minecraft Bedrock\nyx-profiles\<id>`
//!   * before a start, `Users` is turned into a folder link (junction) to the folder of the chosen instance
//!   * the first time, the real `Users` folder is only renamed to `nyx-profiles\default` (nothing is copied or deleted),
//!     and "Restore normal Bedrock" moves it back
//! The game version cannot be chosen: Bedrock comes from the Microsoft Store and is started through the `minecraft:` link.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use serde_json::{json, Value};

use crate::ui_settings::{copy_tree, write_atomic, CopyStats};

/// Switching the folder link must never run twice at the same time.
static LOCK: Mutex<()> = Mutex::new(());

const DEFAULT_ID: &str = "default";

fn lock() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn quiet(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // no console window
    }
    cmd
}

// ---------------------------------------------------------------------------------------------
// list of instances (only names; the data lives in the profile folders)
// ---------------------------------------------------------------------------------------------

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric())
}

fn store_path(root: &Path) -> PathBuf {
    root.join("bedrock.json")
}

fn load_store(root: &Path) -> Vec<(String, String)> {
    let v: Value = std::fs::read(store_path(root))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null);
    v["instances"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|i| Some((i["id"].as_str()?.to_string(), i["name"].as_str()?.to_string())))
                .filter(|(id, _)| valid_id(id) && id != DEFAULT_ID)
                .collect()
        })
        .unwrap_or_default()
}

fn save_store(root: &Path, list: &[(String, String)]) -> Result<(), String> {
    let v = json!({ "instances": list.iter().map(|(id, name)| json!({ "id": id, "name": name })).collect::<Vec<_>>() });
    std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
    write_atomic(&store_path(root), &serde_json::to_vec_pretty(&v).map_err(|e| e.to_string())?)
}

fn new_id() -> String {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("b{n:x}")
}

fn clean_name(name: &str) -> Result<String, String> {
    let n = name.trim();
    if n.is_empty() {
        Err("Give the instance a name".into())
    } else if n.chars().count() > 40 {
        Err("The name is too long (40 characters at most)".into())
    } else {
        Ok(n.to_string())
    }
}

fn known(root: &Path, id: &str) -> bool {
    id == DEFAULT_ID || load_store(root).iter().any(|(i, _)| i == id)
}

// ---------------------------------------------------------------------------------------------
// folders
// ---------------------------------------------------------------------------------------------

struct Layout {
    users: PathBuf,
    profiles: PathBuf,
}

fn layout() -> Result<Layout, String> {
    if !cfg!(windows) {
        return Err("Bedrock instances work on Windows only".into());
    }
    let base = std::env::var_os("APPDATA")
        .map(|a| PathBuf::from(a).join("Minecraft Bedrock"))
        .ok_or("The Windows data folder was not found")?;
    if !base.is_dir() {
        return Err("Minecraft Bedrock was not found. Start it once from the Microsoft Store or the Xbox app first.".into());
    }
    Ok(Layout { users: base.join("Users"), profiles: base.join("nyx-profiles") })
}

fn norm(p: &Path) -> String {
    p.to_string_lossy()
        .replace('/', "\\")
        .trim_start_matches(r"\\?\")
        .trim_end_matches('\\')
        .to_lowercase()
}

fn is_link(p: &Path) -> bool {
    std::fs::symlink_metadata(p).map(|m| m.file_type().is_symlink()).unwrap_or(false)
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

/// Which instance the game uses right now. Err when `Users` is a link that Nyx did not make.
fn active_id(l: &Layout) -> Result<String, String> {
    if !is_link(&l.users) {
        return Ok(DEFAULT_ID.to_string());
    }
    let foreign = || "The Bedrock Users folder is a link that Nyx did not create, so Nyx leaves it alone.".to_string();
    let target = std::fs::read_link(&l.users).map_err(|_| foreign())?;
    let parent = target.parent().map(norm).unwrap_or_default();
    if parent == norm(&l.profiles) {
        Ok(name_of(&target))
    } else {
        Err(foreign())
    }
}

/// The folder with the data of an instance.
fn profile_dir(l: &Layout, id: &str) -> PathBuf {
    if id == DEFAULT_ID {
        let d = l.profiles.join(DEFAULT_ID);
        if d.is_dir() {
            d
        } else {
            l.users.clone()
        }
    } else {
        l.profiles.join(id)
    }
}

fn bedrock_running() -> bool {
    let mut c = Command::new("tasklist");
    c.args(["/FI", "IMAGENAME eq Minecraft.Windows.exe", "/NH"]);
    quiet(&mut c);
    c.output()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains("Minecraft.Windows.exe"))
        .unwrap_or(false)
}

fn make_junction(link: &Path, target: &Path) -> Result<(), String> {
    let mut c = Command::new("cmd");
    c.args(["/C", "mklink", "/J"]).arg(link).arg(target);
    quiet(&mut c);
    let out = c.output().map_err(|e| format!("Could not link the folder: {e}"))?;
    if out.status.success() && is_link(link) {
        Ok(())
    } else {
        Err(format!(
            "Could not link the folder: {} {}",
            String::from_utf8_lossy(&out.stdout).trim(),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// Lets the game use the data of instance `id`. Nothing is copied or deleted.
fn activate(l: &Layout, id: &str) -> Result<(), String> {
    if bedrock_running() {
        return Err("Close Minecraft Bedrock first".into());
    }
    if active_id(l)? == id {
        return Ok(());
    }
    let default_dir = l.profiles.join(DEFAULT_ID);
    std::fs::create_dir_all(&l.profiles).map_err(|e| e.to_string())?;
    if is_link(&l.users) {
        std::fs::remove_dir(&l.users).map_err(|e| format!("Could not remove the folder link: {e}"))?; // removes only the link
    } else if l.users.exists() {
        // the real folder is the original data: it becomes the "default" instance
        if default_dir.exists() {
            return Err("Both a Users folder and a saved original exist. Please check %appdata%\\Minecraft Bedrock by hand.".into());
        }
        std::fs::rename(&l.users, &default_dir).map_err(|e| format!("Could not move the original data: {e}"))?;
    }
    if id == DEFAULT_ID {
        if default_dir.is_dir() {
            std::fs::rename(&default_dir, &l.users).map_err(|e| format!("Could not move the original data back: {e}"))?;
        }
        return Ok(());
    }
    let target = l.profiles.join(id);
    std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
    if let Err(e) = make_junction(&l.users, &target) {
        // put the original back as well as possible
        if !l.users.exists() && default_dir.is_dir() {
            let _ = std::fs::rename(&default_dir, &l.users);
        }
        return Err(e);
    }
    Ok(())
}

fn open_with_windows(arg: &std::ffi::OsStr) -> Result<(), String> {
    let mut c = Command::new("cmd");
    c.args(["/C", "start", ""]).arg(arg);
    quiet(&mut c);
    c.spawn().map(|_| ()).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------------------------
// what the UI asks for
// ---------------------------------------------------------------------------------------------

pub fn state(root: &Path) -> Value {
    let l = layout().ok();
    let found = l.is_some();
    let (active, problem) = match &l {
        Some(l) => match active_id(l) {
            Ok(a) => (a, Value::Null),
            Err(e) => (String::new(), json!(e)),
        },
        None => (DEFAULT_ID.to_string(), Value::Null),
    };
    let adopted = l.as_ref().map(|l| l.profiles.join(DEFAULT_ID).is_dir()).unwrap_or(false);
    let mut instances = Vec::new();
    if found {
        instances.push(json!({ "id": DEFAULT_ID, "name": "Minecraft Bedrock (original data)", "default": true, "active": active == DEFAULT_ID }));
    }
    for (id, name) in load_store(root) {
        let is_active = id == active;
        instances.push(json!({ "id": id, "name": name, "default": false, "active": is_active }));
    }
    json!({
        "supported": cfg!(windows),
        "found": found,
        "active": active,
        "problem": problem,
        "restorable": adopted || (!active.is_empty() && active != DEFAULT_ID),
        "instances": instances,
    })
}

pub fn create(root: &Path, name: &str) -> Result<Value, String> {
    let _g = lock();
    let name = clean_name(name)?;
    let mut list = load_store(root);
    let id = new_id();
    list.push((id.clone(), name.clone()));
    save_store(root, &list)?;
    Ok(json!({ "id": id, "name": name }))
}

pub fn rename(root: &Path, id: &str, name: &str) -> Result<(), String> {
    let _g = lock();
    let name = clean_name(name)?;
    let mut list = load_store(root);
    let Some(entry) = list.iter_mut().find(|(i, _)| i == id) else {
        return Err("This instance does not exist".into());
    };
    entry.1 = name;
    save_store(root, &list)
}

pub fn delete(root: &Path, id: &str) -> Result<(), String> {
    let _g = lock();
    let mut list = load_store(root);
    if !list.iter().any(|(i, _)| i == id) {
        return Err("This instance does not exist".into());
    }
    if let Ok(l) = layout() {
        if active_id(&l).ok().as_deref() == Some(id) {
            return Err("Bedrock uses this instance right now. Use \"Restore normal Bedrock\" first.".into());
        }
        let dir = l.profiles.join(id);
        if dir.is_dir() {
            std::fs::remove_dir_all(&dir).map_err(|e| format!("Could not delete the data: {e}"))?;
        }
    }
    list.retain(|(i, _)| i != id);
    save_store(root, &list)
}

pub fn duplicate(root: &Path, id: &str) -> Result<Value, String> {
    let _g = lock();
    if !known(root, id) {
        return Err("This instance does not exist".into());
    }
    if bedrock_running() {
        return Err("Close Minecraft Bedrock first".into());
    }
    let l = layout()?;
    let mut list = load_store(root);
    let base_name = list.iter().find(|(i, _)| i == id).map(|(_, n)| n.clone()).unwrap_or_else(|| "Minecraft Bedrock".to_string());
    let name: String = format!("{base_name} copy").chars().take(40).collect();
    let new = new_id();
    let src = profile_dir(&l, id);
    let dst = l.profiles.join(&new);
    std::fs::create_dir_all(&l.profiles).map_err(|e| e.to_string())?;
    if src.exists() {
        let mut st = CopyStats::default();
        if let Err(e) = copy_tree(&src, &dst, &mut st) {
            let _ = std::fs::remove_dir_all(&dst);
            return Err(e);
        }
    } else {
        std::fs::create_dir_all(&dst).map_err(|e| e.to_string())?;
    }
    list.push((new.clone(), name.clone()));
    save_store(root, &list)?;
    Ok(json!({ "id": new, "name": name }))
}

pub fn play(root: &Path, id: &str) -> Result<(), String> {
    let _g = lock();
    if !known(root, id) {
        return Err("This instance does not exist".into());
    }
    let l = layout()?;
    activate(&l, id)?;
    open_with_windows(std::ffi::OsStr::new("minecraft:"))
}

pub fn restore(_root: &Path) -> Result<(), String> {
    let _g = lock();
    let l = layout()?;
    activate(&l, DEFAULT_ID)
}

pub fn open_folder(root: &Path, id: &str) -> Result<(), String> {
    if !known(root, id) {
        return Err("This instance does not exist".into());
    }
    let l = layout()?;
    let dir = profile_dir(&l, id);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut c = Command::new("explorer");
    c.arg(&dir);
    c.spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Switches to the instance and lets Windows open the file: Minecraft imports .mcpack, .mcaddon and .mcworld itself.
pub fn import_file(root: &Path, id: &str, file: &str) -> Result<(), String> {
    let _g = lock();
    if !known(root, id) {
        return Err("This instance does not exist".into());
    }
    let path = Path::new(file);
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !["mcpack", "mcaddon", "mcworld", "mctemplate"].contains(&ext.as_str()) || !path.is_file() {
        return Err("Choose a .mcpack, .mcaddon, .mcworld or .mctemplate file".into());
    }
    let l = layout()?;
    activate(&l, id)?;
    open_with_windows(path.as_os_str())
}

pub fn details(root: &Path, id: &str) -> Result<Value, String> {
    if !known(root, id) {
        return Err("This instance does not exist".into());
    }
    let l = layout()?;
    let dir = profile_dir(&l, id);
    let mut v = details_in(&dir);
    v["path"] = json!(dir.display().to_string());
    Ok(v)
}

fn sorted_dirs(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

fn read_name(path: &Path) -> Option<String> {
    let s = std::fs::read_to_string(path).ok()?;
    let s = s.trim();
    if s.is_empty() {
        None
    } else {
        Some(s.chars().take(80).collect())
    }
}

fn pack_name(dir: &Path) -> String {
    let fallback = name_of(dir);
    std::fs::read(dir.join("manifest.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(b.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(&b)).ok())
        .and_then(|v| v["header"]["name"].as_str().map(str::to_string))
        .filter(|n| !n.trim().is_empty() && !n.starts_with("pack."))
        .unwrap_or(fallback)
}

/// Worlds and packs inside a `Users` folder (the Shared folder and every account folder).
pub fn details_in(dir: &Path) -> Value {
    let mut worlds = Vec::new();
    let mut packs = Vec::new();
    for user in sorted_dirs(dir) {
        let who = name_of(&user);
        let com = user.join("games").join("com.mojang");
        for w in sorted_dirs(&com.join("minecraftWorlds")).into_iter().take(500) {
            let folder = name_of(&w);
            let name = read_name(&w.join("levelname.txt")).unwrap_or_else(|| folder.clone());
            worlds.push(json!({ "user": who, "name": name, "folder": folder }));
        }
        for (kind, sub) in [("resource", "resource_packs"), ("behavior", "behavior_packs")] {
            for p in sorted_dirs(&com.join(sub)).into_iter().take(500) {
                packs.push(json!({ "user": who, "kind": kind, "name": pack_name(&p) }));
            }
        }
    }
    json!({ "worlds": worlds, "packs": packs })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("nyx-bedrock-{name}-{n}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn ids_and_names() {
        assert!(valid_id("b1f3a") && valid_id("default"));
        assert!(!valid_id("") && !valid_id("../x") && !valid_id("a b") && !valid_id(&"a".repeat(41)));
        assert_eq!(clean_name("  My world  ").unwrap(), "My world");
        assert!(clean_name("   ").is_err() && clean_name(&"x".repeat(41)).is_err());
        assert!(new_id().starts_with('b') && valid_id(&new_id()));
    }

    #[test]
    fn paths_compare_like_windows() {
        assert_eq!(norm(Path::new(r"\\?\C:\Users\X\AppData\Roaming\Minecraft Bedrock\nyx-profiles\")), r"c:\users\x\appdata\roaming\minecraft bedrock\nyx-profiles");
        assert_eq!(norm(Path::new("C:/A/b")), r"c:\a\b");
    }

    #[test]
    fn store_roundtrip_and_create() {
        let root = tmp("store");
        assert!(load_store(&root).is_empty());
        let a = create(&root, "Survival").unwrap();
        let b = create(&root, "Add-on tests").unwrap();
        let id_a = a["id"].as_str().unwrap().to_string();
        assert_ne!(a["id"], b["id"]);
        assert_eq!(load_store(&root).len(), 2);
        rename(&root, &id_a, "Survival 2").unwrap();
        assert!(load_store(&root).iter().any(|(i, n)| *i == id_a && n == "Survival 2"));
        assert!(rename(&root, "default", "x").is_err());
        assert!(known(&root, "default") && known(&root, &id_a) && !known(&root, "nope"));
        // a hand-edited file cannot smuggle in a path or the default id
        std::fs::write(store_path(&root), r#"{"instances":[{"id":"../x","name":"bad"},{"id":"default","name":"bad"},{"id":"ok1","name":"fine"}]}"#).unwrap();
        assert_eq!(load_store(&root), vec![("ok1".to_string(), "fine".to_string())]);
    }

    #[test]
    fn worlds_and_packs_are_listed() {
        let users = tmp("details");
        let put = |p: PathBuf, text: &str| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        let shared = users.join("Shared/games/com.mojang");
        put(shared.join("minecraftWorlds/abc123=/levelname.txt"), "Home world\n");
        put(shared.join("minecraftWorlds/nolevelname/level.dat"), "x");
        put(shared.join("resource_packs/rp1/manifest.json"), "\u{feff}{\"header\":{\"name\":\"Cool textures\"}}");
        put(shared.join("behavior_packs/bp1/manifest.json"), r#"{"header":{"name":"pack.name"}}"#);
        put(users.join("1234/games/com.mojang/minecraftWorlds/w/levelname.txt"), "Account world");
        let d = details_in(&users);
        let worlds: Vec<String> = d["worlds"].as_array().unwrap().iter().map(|w| w["name"].as_str().unwrap().to_string()).collect();
        assert!(worlds.contains(&"Account world".to_string()) && worlds.contains(&"Home world".to_string()) && worlds.contains(&"nolevelname".to_string()));
        let packs = d["packs"].as_array().unwrap();
        assert!(packs.iter().any(|p| p["kind"] == "resource" && p["name"] == "Cool textures"));
        assert!(packs.iter().any(|p| p["kind"] == "behavior" && p["name"] == "bp1")); // unreadable key: the folder name
    }
}
