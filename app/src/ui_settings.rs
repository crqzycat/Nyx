//! Central launcher settings (`settings.json`), theme files, backups and play statistics.
//!
//! Everything in here depends only on `std`, `serde_json` and `base64`, so it can be tested
//! without the rest of the app. The Tauri commands that wrap it live in `main.rs`.

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// Bump this when the shape of `settings.json` changes and add a step to `migrate`.
pub const CURRENT_VERSION: u64 = 1;

const MAX_SETTINGS_BYTES: u64 = 2 * 1024 * 1024;
const MAX_THEME_BYTES: u64 = 64 * 1024;
const MAX_IMAGE_BYTES: u64 = 25 * 1024 * 1024;
const MAX_SESSIONS: usize = 20_000;

pub struct Paths {
    pub root: PathBuf,
}

impl Paths {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }
    pub fn settings(&self) -> PathBuf {
        self.root.join("settings.json")
    }
    pub fn themes(&self) -> PathBuf {
        self.root.join("themes")
    }
    pub fn backgrounds(&self) -> PathBuf {
        self.root.join("backgrounds")
    }
    pub fn stats(&self) -> PathBuf {
        self.root.join("stats.json")
    }
}

// ---------------------------------------------------------------------------------------------
// defaults, merge, migration
// ---------------------------------------------------------------------------------------------

pub fn defaults() -> Value {
    json!({
        "schemaVersion": CURRENT_VERSION,
        "appearance": {
            "theme": "nyx-violet",
            "followSystem": false,
            "accent": null,
            "background": {
                "type": "none",
                "value": "",
                "gradient": { "from": "#2a1458", "to": "#0d0b14", "angle": 135 },
                "blur": 12,
                "panelOpacity": 0.85,
                "instanceBanner": true
            },
            "radius": 12,
            "density": "comfortable",
            "fontFamily": "system",
            "customFont": "",
            "fontSize": 14,
            "uiScale": 1.0,
            "animations": true,
            "buttonStyle": "3d"
        },
        "library": {
            "view": "cards",
            "cardSize": 220,
            "cardFields": ["playtime", "loader", "version"],
            "sortBy": "lastPlayed",
            "favoritesFirst": true,
            "groups": [],
            "order": [],
            "tagFilter": "",
            "showToolbar": false
        },
        "sidebar": {
            "items": [
                { "id": "home", "visible": true },
                { "id": "instances", "visible": true },
                { "id": "discover", "visible": true },
                { "id": "stats", "visible": true },
                { "id": "settings", "visible": true }
            ],
            "iconsOnly": true,
            "pinnedInstances": []
        },
        "home": {
            "sections": [
                { "id": "recent", "visible": true },
                { "id": "updates", "visible": true },
                { "id": "packs", "visible": true }
            ],
            "recentCount": 5,
            "startTab": "home"
        },
        "instancePage": {
            "layout": "modern",
            "defaultTab": "content",
            "visibleTabs": ["content", "worlds", "screenshots", "files", "logs", "options"],
            "contentColumns": ["version"]
        },
        "behavior": {
            "onLaunch": "keep",
            "autoShowLogs": false,
            "notifyOnExit": true,
            "notifyOnCrash": true,
            "updates": {
                "checkOnStart": false,
                "intervalHours": 0,
                "autoUpdateMods": false,
                "lastCheck": 0
            },
            "confirmDialogs": { "delete": true, "update": true }
        },
        "language": "en",
        "shortcuts": {
            "quickSearch": "Ctrl+K",
            "goHome": "",
            "goLibrary": "",
            "goDiscover": "",
            "goSettings": "",
            "newInstance": "",
            "checkUpdates": ""
        },
        "instances": {}
    })
}

/// Fills in everything `base` has and `v` lacks. Keys only `v` has (unknown or per-id maps) stay.
/// Arrays and scalars from `v` always win; a value of the wrong type is replaced by the default.
pub fn merge_defaults(v: &Value, base: &Value) -> Value {
    match (v, base) {
        (Value::Object(vo), Value::Object(bo)) => {
            let mut out = Map::new();
            for (k, bv) in bo {
                match vo.get(k) {
                    Some(x) => out.insert(k.clone(), merge_defaults(x, bv)),
                    None => out.insert(k.clone(), bv.clone()),
                };
            }
            for (k, x) in vo {
                if !bo.contains_key(k) {
                    out.insert(k.clone(), x.clone());
                }
            }
            Value::Object(out)
        }
        // null in the defaults means "unset, any value is fine"
        (_, Value::Null) => v.clone(),
        (Value::Null, _) => base.clone(),
        _ if std::mem::discriminant(v) == std::mem::discriminant(base) => v.clone(),
        _ => base.clone(),
    }
}

/// Brings any older settings document up to `CURRENT_VERSION`. Never loses unknown keys.
pub fn migrate(mut v: Value) -> Value {
    if !v.is_object() {
        return defaults();
    }
    let mut version = v.get("schemaVersion").and_then(Value::as_u64).unwrap_or(0);
    while version < CURRENT_VERSION {
        v = match version {
            // 0 -> 1: documents without a version (hand written or from a test build).
            0 => v0_to_v1(v),
            _ => v,
        };
        version += 1;
    }
    v["schemaVersion"] = json!(CURRENT_VERSION);
    merge_defaults(&v, &defaults())
}

fn v0_to_v1(mut v: Value) -> Value {
    // Early drafts used flat keys; keep what we can recognise.
    if let Some(obj) = v.as_object_mut() {
        if let Some(accent) = obj.remove("accent") {
            obj.entry("appearance").or_insert_with(|| json!({}));
            obj.get_mut("appearance").unwrap()["accent"] = accent;
        }
        if let Some(layout) = obj.remove("layout") {
            obj.entry("instancePage").or_insert_with(|| json!({}));
            obj.get_mut("instancePage").unwrap()["layout"] = layout;
        }
    }
    v
}

// ---------------------------------------------------------------------------------------------
// file helpers
// ---------------------------------------------------------------------------------------------

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Writes next to the target and renames, so a crash never leaves half a file behind.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

fn read_limited(path: &Path, max: u64) -> Result<Vec<u8>, String> {
    let len = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if len > max {
        return Err(format!("The file is too large ({} KB, at most {} KB)", len / 1024, max / 1024));
    }
    std::fs::read(path).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------------------------
// settings
// ---------------------------------------------------------------------------------------------

pub struct Loaded {
    pub settings: Value,
    /// false when there was no settings file yet (first start, triggers the localStorage migration)
    pub existed: bool,
    /// the file was written by a newer Nyx: it is used as is and must not be saved over
    pub read_only: bool,
    pub notice: Option<String>,
}

pub fn load(paths: &Paths) -> Loaded {
    let file = paths.settings();
    let bytes = match read_limited(&file, MAX_SETTINGS_BYTES) {
        Ok(b) => b,
        Err(_) if !file.exists() => {
            return Loaded { settings: defaults(), existed: false, read_only: false, notice: None }
        }
        Err(e) => {
            return Loaded { settings: defaults(), existed: true, read_only: true, notice: Some(e) }
        }
    };
    let parsed: Result<Value, _> = serde_json::from_slice(&bytes);
    match parsed {
        Ok(v) if v.is_object() => {
            let version = v.get("schemaVersion").and_then(Value::as_u64).unwrap_or(0);
            if version > CURRENT_VERSION {
                return Loaded {
                    settings: merge_defaults(&v, &defaults()),
                    existed: true,
                    read_only: true,
                    notice: Some(format!(
                        "settings.json was written by a newer version of Nyx (schema {version}). It is used read-only."
                    )),
                };
            }
            if version < CURRENT_VERSION {
                // keep the old file before touching it
                let _ = std::fs::copy(&file, file.with_extension(format!("json.v{version}.bak")));
            }
            let migrated = migrate(v);
            Loaded { settings: migrated, existed: true, read_only: false, notice: None }
        }
        _ => {
            // unreadable: keep it for the user and start fresh
            let backup = file.with_extension(format!("json.corrupt-{}", now_secs()));
            let _ = std::fs::rename(&file, &backup);
            Loaded {
                settings: defaults(),
                existed: true,
                read_only: false,
                notice: Some(format!("settings.json could not be read. It was moved to {}", backup.display())),
            }
        }
    }
}

pub fn save(paths: &Paths, value: &Value) -> Result<(), String> {
    if !value.is_object() {
        return Err("The settings must be a JSON object".into());
    }
    let version = value.get("schemaVersion").and_then(Value::as_u64).unwrap_or(0);
    if version != CURRENT_VERSION {
        return Err(format!("Unsupported schema version {version}"));
    }
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_SETTINGS_BYTES {
        return Err("The settings are too large".into());
    }
    // a newer Nyx may have written the file since we read it
    if let Ok(old) = read_limited(&paths.settings(), MAX_SETTINGS_BYTES) {
        let on_disk = serde_json::from_slice::<Value>(&old)
            .ok()
            .and_then(|v| v.get("schemaVersion").and_then(Value::as_u64))
            .unwrap_or(0);
        if on_disk > CURRENT_VERSION {
            return Err("settings.json was written by a newer version of Nyx and is not overwritten".into());
        }
    }
    write_atomic(&paths.settings(), &bytes)
}

// ---------------------------------------------------------------------------------------------
// themes
// ---------------------------------------------------------------------------------------------

pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 48 && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn valid_color(s: &str) -> bool {
    let b = s.strip_prefix('#').unwrap_or("");
    (b.len() == 6 || b.len() == 3) && b.chars().all(|c| c.is_ascii_hexdigit())
}

/// Checks a theme document and returns a cleaned copy (only known keys).
pub fn clean_theme(v: &Value) -> Result<Value, String> {
    let o = v.as_object().ok_or("A theme must be a JSON object")?;
    if o.get("format").and_then(Value::as_str) != Some("nyx-theme") {
        return Err("This is not a Nyx theme file".into());
    }
    let version = o.get("version").and_then(Value::as_u64).unwrap_or(0);
    if version != 1 {
        return Err(format!("Unsupported theme version {version}"));
    }
    let id = o.get("id").and_then(Value::as_str).unwrap_or("");
    if !valid_id(id) {
        return Err("The theme id may only contain a-z, 0-9 and '-' (up to 48 characters)".into());
    }
    let name = o.get("name").and_then(Value::as_str).unwrap_or("").trim();
    if name.is_empty() || name.chars().count() > 40 {
        return Err("The theme name must have 1 to 40 characters".into());
    }
    let base = match o.get("base").and_then(Value::as_str) {
        Some("light") => "light",
        _ => "dark",
    };
    let colors_in = o.get("colors").and_then(Value::as_object).ok_or("The theme has no colors")?;
    let mut colors = Map::new();
    for key in ["bg", "panel", "card", "line", "text", "dim", "accent", "danger"] {
        let c = colors_in.get(key).and_then(Value::as_str).ok_or_else(|| format!("Missing color '{key}'"))?;
        if !valid_color(c) {
            return Err(format!("'{c}' is not a valid color for '{key}' (use #rrggbb)"));
        }
        colors.insert(key.into(), json!(c));
    }
    let radius = o.get("radius").and_then(Value::as_f64).unwrap_or(12.0).clamp(0.0, 28.0);
    let density = match o.get("density").and_then(Value::as_str) {
        Some("compact") => "compact",
        Some("spacious") => "spacious",
        _ => "comfortable",
    };
    let font = o.get("font").and_then(Value::as_str).unwrap_or("system");
    let font = if ["system", "sans", "serif", "mono", "rounded"].contains(&font) { font } else { "system" };
    Ok(json!({
        "format": "nyx-theme", "version": 1, "id": id, "name": name, "base": base,
        "colors": Value::Object(colors), "radius": radius, "density": density, "font": font
    }))
}

pub fn list_themes(paths: &Paths) -> Vec<Value> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(paths.themes()) else { return out };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Ok(bytes) = read_limited(&p, MAX_THEME_BYTES) {
            if let Ok(v) = serde_json::from_slice::<Value>(&bytes) {
                if let Ok(t) = clean_theme(&v) {
                    out.push(t);
                }
            }
        }
    }
    out.sort_by(|a, b| {
        let n = |v: &Value| v["name"].as_str().unwrap_or("").to_lowercase();
        n(a).cmp(&n(b))
    });
    out
}

pub fn save_theme(paths: &Paths, theme: &Value) -> Result<Value, String> {
    let t = clean_theme(theme)?;
    let id = t["id"].as_str().unwrap().to_string();
    let bytes = serde_json::to_vec_pretty(&t).map_err(|e| e.to_string())?;
    write_atomic(&paths.themes().join(format!("{id}.json")), &bytes)?;
    Ok(t)
}

pub fn delete_theme(paths: &Paths, id: &str) -> Result<(), String> {
    if !valid_id(id) {
        return Err("Invalid theme id".into());
    }
    match std::fs::remove_file(paths.themes().join(format!("{id}.json"))) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

pub fn import_theme(paths: &Paths, file: &Path) -> Result<Value, String> {
    if file.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).as_deref() != Some("json") {
        return Err("Choose a .json theme file".into());
    }
    let bytes = read_limited(file, MAX_THEME_BYTES)?;
    let v: Value = serde_json::from_slice(&bytes).map_err(|_| "This file is not valid JSON".to_string())?;
    save_theme(paths, &v)
}

pub fn export_theme(theme: &Value, file: &Path) -> Result<(), String> {
    let t = clean_theme(theme)?;
    let bytes = serde_json::to_vec_pretty(&t).map_err(|e| e.to_string())?;
    write_atomic(file, &bytes)
}

// ---------------------------------------------------------------------------------------------
// background images (copied into the settings folder, never linked)
// ---------------------------------------------------------------------------------------------

fn image_mime(ext: &str) -> Option<&'static str> {
    match ext {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        _ => None,
    }
}

/// Copies the chosen image to `backgrounds/` and returns the stored file name.
pub fn import_background(paths: &Paths, src: &Path) -> Result<String, String> {
    let ext = src.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).unwrap_or_default();
    image_mime(&ext).ok_or("Choose a PNG, JPG, WebP or GIF image")?;
    let bytes = read_limited(src, MAX_IMAGE_BYTES)?;
    // a name derived from the content: choosing the same image twice does not duplicate it
    let mut h: u64 = 0xcbf29ce484222325;
    for b in &bytes {
        h = (h ^ *b as u64).wrapping_mul(0x100000001b3);
    }
    let name = format!("bg-{h:016x}.{ext}");
    write_atomic(&paths.backgrounds().join(&name), &bytes)?;
    Ok(name)
}

fn safe_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 80
        && !name.contains(['/', '\\', ':'])
        && !name.starts_with('.')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

pub fn background_data_url(paths: &Paths, name: &str) -> Result<String, String> {
    if !safe_file_name(name) {
        return Err("Invalid file name".into());
    }
    let ext = Path::new(name).extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).unwrap_or_default();
    let mime = image_mime(&ext).ok_or("Unknown image type")?;
    let bytes = read_limited(&paths.backgrounds().join(name), MAX_IMAGE_BYTES)?;
    Ok(format!("data:{mime};base64,{}", B64.encode(bytes)))
}

/// Deletes images no setting refers to any more.
pub fn prune_backgrounds(paths: &Paths, keep: &str) {
    let Ok(rd) = std::fs::read_dir(paths.backgrounds()) else { return };
    for e in rd.flatten() {
        if e.file_name().to_string_lossy() != keep {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

// ---------------------------------------------------------------------------------------------
// backup: settings + themes + background image in one file
// ---------------------------------------------------------------------------------------------

pub fn export_backup(paths: &Paths, settings: &Value, file: &Path) -> Result<(), String> {
    let mut background = Value::Null;
    if let Some(name) = settings["appearance"]["background"]["value"].as_str().filter(|n| !n.is_empty()) {
        if let Ok(url) = background_data_url(paths, name) {
            background = json!({ "name": name, "dataUrl": url });
        }
    }
    let doc = json!({
        "format": "nyx-backup", "version": 1, "created": now_secs(),
        "settings": settings,
        "themes": list_themes(paths),
        "background": background
    });
    let bytes = serde_json::to_vec_pretty(&doc).map_err(|e| e.to_string())?;
    write_atomic(file, &bytes)
}

pub struct Restored {
    pub settings: Value,
    pub themes: usize,
}

/// Validates a backup and applies it. Returns the migrated settings.
pub fn import_backup(paths: &Paths, file: &Path) -> Result<Restored, String> {
    let bytes = read_limited(file, MAX_IMAGE_BYTES * 2)?;
    let doc: Value = serde_json::from_slice(&bytes).map_err(|_| "This file is not valid JSON".to_string())?;
    if doc["format"].as_str() != Some("nyx-backup") {
        return Err("This is not a Nyx backup file".into());
    }
    if doc["version"].as_u64() != Some(1) {
        return Err("This backup was made by a different version of Nyx".into());
    }
    let incoming = doc["settings"].clone();
    let version = incoming.get("schemaVersion").and_then(Value::as_u64).unwrap_or(0);
    if !incoming.is_object() || version > CURRENT_VERSION {
        return Err("The settings in this backup are from a newer version of Nyx".into());
    }
    let mut settings = migrate(incoming);

    // clean everything first, write afterwards: a broken backup changes nothing
    let mut themes = Vec::new();
    if let Some(list) = doc["themes"].as_array() {
        for t in list {
            themes.push(clean_theme(t)?);
        }
    }
    let mut background_file: Option<(String, Vec<u8>)> = None;
    if let Some(name) = doc["background"]["name"].as_str() {
        let url = doc["background"]["dataUrl"].as_str().unwrap_or("");
        let data = url.split_once(";base64,").map(|(_, d)| d).ok_or("The background image in the backup is damaged")?;
        let raw = B64.decode(data).map_err(|_| "The background image in the backup is damaged".to_string())?;
        if !safe_file_name(name) || raw.len() as u64 > MAX_IMAGE_BYTES {
            return Err("The background image in the backup is not valid".into());
        }
        let ext = Path::new(name).extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).unwrap_or_default();
        image_mime(&ext).ok_or("The background image in the backup is not valid")?;
        background_file = Some((name.to_string(), raw));
    }
    if background_file.is_none() {
        settings["appearance"]["background"]["value"] = json!("");
        if settings["appearance"]["background"]["type"] == "image" {
            settings["appearance"]["background"]["type"] = json!("none");
        }
    }

    for t in &themes {
        save_theme(paths, t)?;
    }
    if let Some((name, raw)) = background_file {
        write_atomic(&paths.backgrounds().join(name), &raw)?;
    }
    save(paths, &settings)?;
    Ok(Restored { settings, themes: themes.len() })
}

// ---------------------------------------------------------------------------------------------
// play statistics (one record per game session)
// ---------------------------------------------------------------------------------------------

pub fn record_session(paths: &Paths, instance_id: &str, start: u64, secs: u64) {
    if secs == 0 {
        return;
    }
    let file = paths.stats();
    let mut doc: Value = std::fs::read(&file)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({ "version": 1, "sessions": [] }));
    let Some(list) = doc["sessions"].as_array_mut() else { return };
    list.push(json!({ "id": instance_id, "start": start, "secs": secs }));
    if list.len() > MAX_SESSIONS {
        let cut = list.len() - MAX_SESSIONS;
        list.drain(0..cut);
    }
    if let Ok(bytes) = serde_json::to_vec(&doc) {
        let _ = write_atomic(&file, &bytes);
    }
}

pub fn load_sessions(paths: &Paths) -> Value {
    std::fs::read(paths.stats())
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v.get("sessions").cloned())
        .filter(Value::is_array)
        .unwrap_or_else(|| json!([]))
}

// ---------------------------------------------------------------------------------------------
// per-instance launch options (stored in settings.json under instances.<id>.launch)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Default, PartialEq)]
pub struct LaunchOptions {
    pub override_window: bool,
    pub fullscreen: bool,
    pub width: u32,
    pub height: u32,
    pub env: Vec<(String, String)>,
    pub pre: String,
    pub post: String,
}

fn valid_env_name(k: &str) -> bool {
    let mut chars = k.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    k.len() <= 64 && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Reads and sanitises the launch options of one instance. Bad entries are dropped, never trusted.
pub fn launch_options(settings: &Value, id: &str) -> LaunchOptions {
    let l = &settings["instances"][id]["launch"];
    let text = |key: &str| -> String {
        let s = l[key].as_str().unwrap_or("").trim().to_string();
        if s.len() > 2000 || s.contains('\0') { String::new() } else { s }
    };
    let mut env = Vec::new();
    if let Some(list) = l["env"].as_array() {
        for e in list.iter().take(64) {
            let k = e["key"].as_str().unwrap_or("").trim();
            let v = e["value"].as_str().unwrap_or("");
            if valid_env_name(k) && !v.contains('\0') && v.len() <= 4000 {
                env.push((k.to_string(), v.to_string()));
            }
        }
    }
    LaunchOptions {
        override_window: l["overrideWindow"].as_bool().unwrap_or(false),
        fullscreen: l["fullscreen"].as_bool().unwrap_or(false),
        width: l["width"].as_u64().unwrap_or(0).clamp(0, 16384) as u32,
        height: l["height"].as_u64().unwrap_or(0).clamp(0, 16384) as u32,
        env,
        pre: text("pre"),
        post: text("post"),
    }
}

/// "keep" | "minimize" | "hide"
pub fn on_launch(settings: &Value) -> &'static str {
    match settings["behavior"]["onLaunch"].as_str() {
        Some("minimize") => "minimize",
        Some("hide") => "hide",
        _ => "keep",
    }
}

// ---------------------------------------------------------------------------------------------
// skin upload helpers
// ---------------------------------------------------------------------------------------------

/// Minecraft skins are 64x64 (or the old 64x32) PNG files.
pub fn check_skin_png(bytes: &[u8]) -> Result<(), String> {
    const SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if bytes.len() < 33 || bytes[..8] != SIG {
        return Err("This is not a PNG image".into());
    }
    if bytes.len() > 1024 * 1024 {
        return Err("The skin file is too large".into());
    }
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    if w != 64 || (h != 64 && h != 32) {
        return Err(format!("A skin must be 64x64 pixels (this image is {w}x{h})"));
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// options.txt: window size and fullscreen without touching the launch code
// ---------------------------------------------------------------------------------------------

/// Sets keys in a Minecraft `options.txt` and keeps every other line.
pub fn patch_options_txt(existing: &str, set: &[(&str, String)]) -> String {
    let mut lines: Vec<String> = existing.lines().map(String::from).collect();
    for (key, value) in set {
        let prefix = format!("{key}:");
        match lines.iter_mut().find(|l| l.starts_with(&prefix)) {
            Some(l) => *l = format!("{key}:{value}"),
            None => lines.push(format!("{key}:{value}")),
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> Paths {
        let dir = std::env::temp_dir().join(format!("nyx-test-{name}-{}", now_secs()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Paths::new(dir)
    }

    #[test]
    fn missing_file_gives_defaults_and_flag() {
        let p = tmp("missing");
        let l = load(&p);
        assert!(!l.existed);
        assert_eq!(l.settings["schemaVersion"], CURRENT_VERSION);
    }

    #[test]
    fn migrates_unversioned_and_keeps_unknown_keys() {
        let v = json!({ "accent": "#ff0000", "layout": "classic", "mine": { "x": 1 } });
        let m = migrate(v);
        assert_eq!(m["appearance"]["accent"], "#ff0000");
        assert_eq!(m["instancePage"]["layout"], "classic");
        assert_eq!(m["mine"]["x"], 1);
        assert_eq!(m["schemaVersion"], CURRENT_VERSION);
        assert_eq!(m["library"]["view"], "cards");
    }

    #[test]
    fn wrong_types_fall_back_to_defaults() {
        let m = merge_defaults(&json!({ "language": 5, "appearance": { "radius": "big" } }), &defaults());
        assert_eq!(m["language"], "en");
        assert_eq!(m["appearance"]["radius"], 12);
    }

    #[test]
    fn newer_schema_is_read_only() {
        let p = tmp("newer");
        std::fs::write(p.settings(), r#"{"schemaVersion": 99, "language": "de"}"#).unwrap();
        let l = load(&p);
        assert!(l.read_only);
        assert_eq!(l.settings["language"], "de");
    }

    #[test]
    fn corrupt_file_is_moved_away() {
        let p = tmp("corrupt");
        std::fs::write(p.settings(), "{ nope").unwrap();
        let l = load(&p);
        assert!(l.notice.is_some());
        assert!(!p.settings().exists());
    }

    #[test]
    fn save_and_load_roundtrip() {
        let p = tmp("roundtrip");
        let mut s = defaults();
        s["language"] = json!("de");
        save(&p, &s).unwrap();
        assert_eq!(load(&p).settings["language"], "de");
    }

    fn theme(id: &str) -> Value {
        json!({ "format": "nyx-theme", "version": 1, "id": id, "name": "T", "base": "dark",
            "colors": { "bg": "#000000", "panel": "#111111", "card": "#222222", "line": "#333333",
                        "text": "#ffffff", "dim": "#999999", "accent": "#8b5cf6", "danger": "#ef4444" },
            "radius": 10, "density": "compact", "font": "mono" })
    }

    #[test]
    fn theme_validation() {
        assert!(clean_theme(&theme("ok-1")).is_ok());
        assert!(clean_theme(&theme("../evil")).is_err());
        let mut bad = theme("x");
        bad["colors"]["bg"] = json!("red");
        assert!(clean_theme(&bad).is_err());
    }

    #[test]
    fn theme_save_list_delete() {
        let p = tmp("themes");
        save_theme(&p, &theme("one")).unwrap();
        assert_eq!(list_themes(&p).len(), 1);
        delete_theme(&p, "one").unwrap();
        assert!(list_themes(&p).is_empty());
        assert!(delete_theme(&p, "../x").is_err());
    }

    #[test]
    fn backup_roundtrip_including_background() {
        let p = tmp("backup");
        let src = p.root.join("pic.png");
        std::fs::write(&src, b"fakepng").unwrap();
        let name = import_background(&p, &src).unwrap();
        save_theme(&p, &theme("mine")).unwrap();
        let mut s = defaults();
        s["appearance"]["background"]["type"] = json!("image");
        s["appearance"]["background"]["value"] = json!(name);
        let file = p.root.join("backup.json");
        export_backup(&p, &s, &file).unwrap();

        let q = tmp("backup-restore");
        let r = import_backup(&q, &file).unwrap();
        assert_eq!(r.themes, 1);
        assert_eq!(r.settings["appearance"]["background"]["value"], name);
        assert!(q.backgrounds().join(&name).exists());
        assert_eq!(load(&q).settings["appearance"]["background"]["type"], "image");
    }

    #[test]
    fn broken_backup_changes_nothing() {
        let p = tmp("badbackup");
        let mut doc = json!({ "format": "nyx-backup", "version": 1, "settings": defaults(), "themes": [theme("a")] });
        doc["themes"][0]["colors"]["bg"] = json!("nope");
        let file = p.root.join("b.json");
        std::fs::write(&file, doc.to_string()).unwrap();
        assert!(import_backup(&p, &file).is_err());
        assert!(!p.settings().exists());
        assert!(list_themes(&p).is_empty());
    }

    #[test]
    fn background_names_are_checked() {
        let p = tmp("bgname");
        assert!(background_data_url(&p, "../secret.png").is_err());
        assert!(background_data_url(&p, "a/b.png").is_err());
    }

    #[test]
    fn sessions_are_recorded_and_capped() {
        let p = tmp("sessions");
        record_session(&p, "a", 100, 60);
        record_session(&p, "a", 200, 0); // ignored
        record_session(&p, "b", 300, 30);
        assert_eq!(load_sessions(&p).as_array().unwrap().len(), 2);
    }

    #[test]
    fn skin_png_checks() {
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
        png.extend_from_slice(&64u32.to_be_bytes());
        png.extend_from_slice(&64u32.to_be_bytes());
        png.extend_from_slice(&[0; 20]);
        assert!(check_skin_png(&png).is_ok());
        png[20..24].copy_from_slice(&128u32.to_be_bytes());
        assert!(check_skin_png(&png).is_err());
        assert!(check_skin_png(b"hello").is_err());
    }

    #[test]
    fn launch_options_are_sanitised() {
        let mut s = defaults();
        s["instances"]["a"] = json!({ "launch": {
            "overrideWindow": true, "fullscreen": false, "width": 1280, "height": 99999,
            "env": [ { "key": "GOOD_1", "value": "x" }, { "key": "bad key", "value": "y" },
                     { "key": "A=B", "value": "y" }, { "key": "OK", "value": "nul\u{0000}" } ],
            "pre": "  echo hi  ", "post": ""
        } });
        let o = launch_options(&s, "a");
        assert!(o.override_window);
        assert_eq!(o.width, 1280);
        assert_eq!(o.height, 16384);
        assert_eq!(o.env, vec![("GOOD_1".to_string(), "x".to_string())]);
        assert_eq!(o.pre, "echo hi");
        assert_eq!(launch_options(&s, "missing"), LaunchOptions::default());
    }

    #[test]
    fn on_launch_values() {
        let mut s = defaults();
        assert_eq!(on_launch(&s), "keep");
        s["behavior"]["onLaunch"] = json!("hide");
        assert_eq!(on_launch(&s), "hide");
        s["behavior"]["onLaunch"] = json!("weird");
        assert_eq!(on_launch(&s), "keep");
    }

    #[test]
    fn save_refuses_to_overwrite_newer_file() {
        let p = tmp("nooverwrite");
        std::fs::write(p.settings(), r#"{"schemaVersion": 99}"#).unwrap();
        assert!(save(&p, &defaults()).is_err());
    }

    #[test]
    fn options_txt_patching() {
        let out = patch_options_txt("fov:70.0\nfullscreen:false\n", &[("fullscreen", "true".into()), ("overrideWidth", "1280".into())]);
        assert!(out.contains("fov:70.0"));
        assert!(out.contains("fullscreen:true"));
        assert!(!out.contains("fullscreen:false"));
        assert!(out.contains("overrideWidth:1280"));
    }
}
