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
const MAX_SOUND_BYTES: u64 = 6 * 1024 * 1024;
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
    pub fn sounds(&self) -> PathBuf {
        self.root.join("sounds")
    }
    pub fn stats(&self) -> PathBuf {
        self.root.join("stats.json")
    }
    pub fn skins(&self) -> PathBuf {
        self.root.join("skins")
    }
    pub fn capes(&self) -> PathBuf {
        self.root.join("capes")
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
            "buttonStyle": "3d",
            "customCss": "",
            "customCssEnabled": false,
            "shadow": "none",
            "borderWidth": 1,
            "glassBlur": 10,
            "gradients": 0,
            "playButton": { "style": "solid", "size": "normal" },
            "schedule": { "enabled": false, "dayTheme": "light", "nightTheme": "nyx-violet", "from": "07:00", "to": "19:00" }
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
                { "id": "skins", "visible": true },
                { "id": "stats", "visible": true },
                { "id": "settings", "visible": true }
            ],
            "iconsOnly": true,
            "position": "left",
            "pinnedInstances": []
        },
        "home": {
            "sections": [
                { "id": "recent", "visible": true },
                { "id": "updates", "visible": true },
                { "id": "packs", "visible": true },
                { "id": "favinst", "visible": false },
                { "id": "stats", "visible": false }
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
        "sounds": {
            "enabled": false,
            "volume": 0.6,
            "click": { "kind": "none", "file": "" },
            "launch": { "kind": "none", "file": "" },
            "ready": { "kind": "none", "file": "" },
            "crash": { "kind": "none", "file": "" }
        },
        "inGame": { "menuTheme": true, "colors": { "bg": "#0d0b14", "accent": "#8b5cf6" } },
        "favorites": { "items": [], "onCreate": "ask" },
        "instanceSync": { "source": "", "categories": ["options", "servers"], "onCreate": "ask", "beforeLaunch": false },
        "search": { "mode": "infinite" },
        "skins": { "sort": "added", "collapsed": { "your": false, "defaults": false, "capes": false, "customCapes": false } },
        "language": "en",
        "shortcuts": {
            "quickSearch": "Ctrl+K",
            "goHome": "",
            "goLibrary": "",
            "goDiscover": "",
            "goSettings": "",
            "newInstance": "",
            "checkUpdates": "",
            "playLast": "",
            "toggleHovered": ""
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
    // optional, so theme files from before the effects existed still load
    let fx = o.get("effects").and_then(Value::as_object);
    let shadow = match fx.and_then(|f| f.get("shadow")).and_then(Value::as_str) {
        Some("soft") => "soft",
        Some("strong") => "strong",
        _ => "none",
    };
    let num = |key: &str, default: f64, min: f64, max: f64| {
        fx.and_then(|f| f.get(key)).and_then(Value::as_f64).unwrap_or(default).clamp(min, max).round()
    };
    let effects = json!({
        "shadow": shadow,
        "borderWidth": num("borderWidth", 1.0, 0.0, 3.0),
        "glassBlur": num("glassBlur", 10.0, 0.0, 30.0),
        "gradients": num("gradients", 0.0, 0.0, 100.0)
    });
    Ok(json!({
        "format": "nyx-theme", "version": 1, "id": id, "name": name, "base": base,
        "colors": Value::Object(colors), "radius": radius, "density": density, "font": font,
        "effects": effects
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
    let name = format!("bg-{:016x}.{ext}", fnv64(&bytes));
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
// custom sounds (copied into the settings folder, never linked)
// ---------------------------------------------------------------------------------------------

fn sound_mime(ext: &str) -> Option<&'static str> {
    match ext {
        "mp3" => Some("audio/mpeg"),
        "wav" => Some("audio/wav"),
        "ogg" | "oga" => Some("audio/ogg"),
        "flac" => Some("audio/flac"),
        "m4a" => Some("audio/mp4"),
        _ => None,
    }
}

/// Copies the chosen sound to `sounds/` and returns the stored file name.
pub fn import_sound(paths: &Paths, src: &Path) -> Result<String, String> {
    let ext = src.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).unwrap_or_default();
    sound_mime(&ext).ok_or("Choose an MP3, WAV, OGG, FLAC or M4A file")?;
    let bytes = read_limited(src, MAX_SOUND_BYTES)?;
    let name = format!("snd-{:016x}.{ext}", fnv64(&bytes));
    write_atomic(&paths.sounds().join(&name), &bytes)?;
    Ok(name)
}

pub fn sound_data_url(paths: &Paths, name: &str) -> Result<String, String> {
    if !safe_file_name(name) {
        return Err("Invalid file name".into());
    }
    let ext = Path::new(name).extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).unwrap_or_default();
    let mime = sound_mime(&ext).ok_or("Unknown sound type")?;
    let bytes = read_limited(&paths.sounds().join(name), MAX_SOUND_BYTES)?;
    Ok(format!("data:{mime};base64,{}", B64.encode(bytes)))
}

/// Deletes sounds no setting refers to any more.
pub fn prune_sounds(paths: &Paths, keep: &[String]) {
    let Ok(rd) = std::fs::read_dir(paths.sounds()) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !keep.contains(&name) {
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

/// The server a session was on, from the game log: the last "Connecting to host, port" line.
/// Port 25565 (the default) is left out. Returns None when the log has no such line (single player).
pub fn last_server_from_log(text: &str) -> Option<String> {
    const MARK: &str = "Connecting to ";
    let line = text.lines().rev().find(|l| l.contains(MARK))?;
    let rest = &line[line.find(MARK)? + MARK.len()..];
    let mut parts = rest.trim().splitn(2, ", ");
    let host = parts.next()?.trim();
    if host.is_empty() {
        return None;
    }
    let port: String = parts.next().unwrap_or("").trim().chars().take_while(|c| c.is_ascii_digit()).collect();
    Some(if port.is_empty() || port == "25565" { host.to_string() } else { format!("{host}:{port}") })
}

pub fn record_session(paths: &Paths, instance_id: &str, start: u64, secs: u64, world: Option<&str>, server: Option<&str>) {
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
    list.push(json!({ "id": instance_id, "start": start, "secs": secs, "world": world, "server": server }));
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
// skin library: every skin the user added, kept in <config>/skins/<id>.png + index.json
// ---------------------------------------------------------------------------------------------

/// FNV-1a over the bytes. The UI computes the same value to recognise a skin it already knows.
pub fn fnv64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h = (h ^ *b as u64).wrapping_mul(0x100000001b3);
    }
    h
}

const MAX_SKINS: usize = 200;

fn valid_skin_id(id: &str) -> bool {
    id.len() == 16 && id.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

/// true = slim (3 pixel arms). Uses the same check as the common skin viewers: the fourth
/// arm column of a slim skin is fully transparent. Old 64x32 skins are always classic.
pub fn detect_slim(bytes: &[u8]) -> Option<bool> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    if info.width != 64 || info.height != 64 {
        return Some(false);
    }
    let (stride, alpha) = match info.color_type {
        png::ColorType::Rgba => (4, 3),
        png::ColorType::GrayscaleAlpha => (2, 1),
        png::ColorType::Rgb | png::ColorType::Grayscale => return Some(false), // no transparency at all
        _ => return None,
    };
    let transparent = |x0: usize, y0: usize, w: usize, h: usize| {
        (y0..y0 + h).all(|y| (x0..x0 + w).all(|x| buf.get(y * info.line_size + x * stride + alpha) == Some(&0)))
    };
    Some(transparent(50, 16, 2, 4) && transparent(54, 20, 2, 12) && transparent(42, 48, 2, 4) && transparent(46, 52, 2, 12))
}

fn skin_index(paths: &Paths) -> Vec<Value> {
    std::fs::read(paths.skins().join("index.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v.get("skins").and_then(Value::as_array).cloned())
        .unwrap_or_default()
}

fn write_skin_index(paths: &Paths, list: &[Value]) -> Result<(), String> {
    let doc = json!({ "version": 1, "skins": list });
    write_atomic(&paths.skins().join("index.json"), &serde_json::to_vec_pretty(&doc).map_err(|e| e.to_string())?)
}

fn clean_skin_name(name: &str) -> String {
    let n: String = name.chars().filter(|c| !c.is_control()).collect::<String>().trim().chars().take(32).collect();
    if n.is_empty() { "Skin".into() } else { n }
}

/// All skins, newest first, each with its image as a `data:` URL.
pub fn skins_list(paths: &Paths) -> Vec<Value> {
    skin_index(paths)
        .into_iter()
        .filter_map(|mut e| {
            let id = e["id"].as_str()?.to_string();
            if !valid_skin_id(&id) {
                return None;
            }
            let bytes = std::fs::read(paths.skins().join(format!("{id}.png"))).ok()?;
            e["image"] = json!(format!("data:image/png;base64,{}", B64.encode(bytes)));
            Some(e)
        })
        .collect()
}

pub fn skin_bytes(paths: &Paths, id: &str) -> Result<(Vec<u8>, String), String> {
    if !valid_skin_id(id) {
        return Err("Invalid skin".into());
    }
    let entry = skin_index(paths).into_iter().find(|e| e["id"] == id).ok_or("This skin is not in your library any more")?;
    let bytes = std::fs::read(paths.skins().join(format!("{id}.png"))).map_err(|e| e.to_string())?;
    Ok((bytes, entry["variant"].as_str().unwrap_or("classic").to_string()))
}

/// Adds a skin. The same image is never stored twice: the existing entry comes back with `existed: true`.
pub fn skin_add(paths: &Paths, bytes: &[u8], name: &str, variant: Option<&str>, source: &str) -> Result<Value, String> {
    check_skin_png(bytes)?;
    let id = format!("{:016x}", fnv64(bytes));
    let mut list = skin_index(paths);
    if let Some(e) = list.iter().find(|e| e["id"] == id.as_str()) {
        let mut e = e.clone();
        e["existed"] = json!(true);
        return Ok(e);
    }
    if list.len() >= MAX_SKINS {
        return Err(format!("You can keep up to {MAX_SKINS} skins. Remove some first."));
    }
    let variant = match variant {
        Some("slim") => "slim",
        Some("classic") => "classic",
        _ => if detect_slim(bytes) == Some(true) { "slim" } else { "classic" },
    };
    let now = now_secs();
    let entry = json!({ "id": id, "name": clean_skin_name(name), "variant": variant, "added": now, "lastUsed": 0, "source": source });
    write_atomic(&paths.skins().join(format!("{id}.png")), bytes)?;
    list.insert(0, entry.clone());
    write_skin_index(paths, &list)?;
    let mut out = entry;
    out["existed"] = json!(false);
    Ok(out)
}

pub fn skin_remove(paths: &Paths, id: &str) -> Result<(), String> {
    if !valid_skin_id(id) {
        return Err("Invalid skin".into());
    }
    let mut list = skin_index(paths);
    list.retain(|e| e["id"] != id);
    write_skin_index(paths, &list)?;
    let _ = std::fs::remove_file(paths.skins().join(format!("{id}.png")));
    Ok(())
}

pub fn skin_update(paths: &Paths, id: &str, name: Option<&str>, variant: Option<&str>) -> Result<Value, String> {
    let mut list = skin_index(paths);
    let e = list.iter_mut().find(|e| e["id"] == id).ok_or("This skin is not in your library any more")?;
    if let Some(n) = name {
        e["name"] = json!(clean_skin_name(n));
    }
    if let Some(v) = variant {
        if v != "classic" && v != "slim" {
            return Err("The model must be classic or slim".into());
        }
        e["variant"] = json!(v);
    }
    let out = e.clone();
    write_skin_index(paths, &list)?;
    Ok(out)
}

/// Remembers that the skin was just put on the account.
pub fn skin_touch(paths: &Paths, id: &str) {
    let mut list = skin_index(paths);
    if let Some(e) = list.iter_mut().find(|e| e["id"] == id) {
        e["lastUsed"] = json!(now_secs());
        let _ = write_skin_index(paths, &list);
    }
}

pub fn valid_player_name(name: &str) -> bool {
    (1..=16).contains(&name.len()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Reads a session server profile and returns (https skin url, is slim).
pub fn parse_texture_profile(profile: &Value) -> Result<(String, bool), String> {
    let prop = profile["properties"]
        .as_array()
        .and_then(|p| p.iter().find(|p| p["name"] == "textures"))
        .ok_or("This player has no skin data")?;
    let raw = B64.decode(prop["value"].as_str().unwrap_or("")).map_err(|_| "The skin data is damaged".to_string())?;
    let doc: Value = serde_json::from_slice(&raw).map_err(|_| "The skin data is damaged".to_string())?;
    let skin = &doc["textures"]["SKIN"];
    let url = skin["url"].as_str().ok_or("This player uses a default skin")?;
    // only ever download from Mojang's texture server
    let rest = url
        .strip_prefix("https://textures.minecraft.net/")
        .or_else(|| url.strip_prefix("http://textures.minecraft.net/"))
        .ok_or("The skin is not on Mojang's texture server")?;
    if rest.is_empty() || rest.contains(['?', '#', ' ']) {
        return Err("The skin address is not valid".into());
    }
    Ok((format!("https://textures.minecraft.net/{rest}"), skin["metadata"]["model"] == "slim"))
}

// ---------------------------------------------------------------------------------------------
// capes: the ones the account owns (from Mojang) and a local library of custom capes
// ---------------------------------------------------------------------------------------------

const MAX_CAPES: usize = 100;

/// A cape texture is a 64x32 PNG (Minecraft's own layout).
pub fn check_cape_png(bytes: &[u8]) -> Result<(), String> {
    const SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if bytes.len() < 33 || bytes[..8] != SIG {
        return Err("This is not a PNG image".into());
    }
    if bytes.len() > 512 * 1024 {
        return Err("The cape file is too large".into());
    }
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    if w != 64 || h != 32 {
        return Err(format!("A cape must be 64x32 pixels (this image is {w}x{h})"));
    }
    Ok(())
}

fn cape_index(paths: &Paths) -> Vec<Value> {
    std::fs::read(paths.capes().join("index.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v.get("capes").and_then(Value::as_array).cloned())
        .unwrap_or_default()
}

fn write_cape_index(paths: &Paths, list: &[Value]) -> Result<(), String> {
    let doc = json!({ "version": 1, "capes": list });
    write_atomic(&paths.capes().join("index.json"), &serde_json::to_vec_pretty(&doc).map_err(|e| e.to_string())?)
}

/// Custom capes, newest first, each with its image as a `data:` URL.
pub fn capes_list(paths: &Paths) -> Vec<Value> {
    cape_index(paths)
        .into_iter()
        .filter_map(|mut e| {
            let id = e["id"].as_str()?.to_string();
            if !valid_skin_id(&id) {
                return None;
            }
            let bytes = std::fs::read(paths.capes().join(format!("{id}.png"))).ok()?;
            e["image"] = json!(format!("data:image/png;base64,{}", B64.encode(bytes)));
            Some(e)
        })
        .collect()
}

pub fn cape_bytes(paths: &Paths, id: &str) -> Result<Vec<u8>, String> {
    if !valid_skin_id(id) {
        return Err("Invalid cape".into());
    }
    std::fs::read(paths.capes().join(format!("{id}.png"))).map_err(|_| "This cape is not in your library any more".to_string())
}

/// Adds a cape. With `replace` the cape being edited is swapped in place (same spot, same date).
/// The same image is never stored twice: the existing entry comes back with `existed: true`.
pub fn cape_add(paths: &Paths, bytes: &[u8], name: &str, replace: Option<&str>) -> Result<Value, String> {
    check_cape_png(bytes)?;
    let id = format!("{:016x}", fnv64(bytes));
    let mut list = cape_index(paths);
    let old_pos = replace.and_then(|r| list.iter().position(|e| e["id"] == r));
    if let Some(e) = list.iter().find(|e| e["id"] == id.as_str()) {
        if old_pos.is_none() || list[old_pos.unwrap()]["id"] == id.as_str() {
            let mut e = e.clone();
            e["existed"] = json!(true);
            return Ok(e);
        }
    }
    if old_pos.is_none() && list.len() >= MAX_CAPES {
        return Err(format!("You can keep up to {MAX_CAPES} custom capes. Remove some first."));
    }
    let added = old_pos.map(|p| list[p]["added"].clone()).unwrap_or_else(|| json!(now_secs()));
    let entry = json!({ "id": id, "name": clean_skin_name(name), "added": added });
    write_atomic(&paths.capes().join(format!("{id}.png")), bytes)?;
    match old_pos {
        Some(p) => {
            let old_id = list[p]["id"].as_str().unwrap_or("").to_string();
            list.retain(|e| e["id"] != id.as_str()); // another entry with the same picture is merged
            let p = list.iter().position(|e| e["id"] == old_id.as_str()).unwrap_or(0);
            list[p] = entry.clone();
            if old_id != id && valid_skin_id(&old_id) {
                let _ = std::fs::remove_file(paths.capes().join(format!("{old_id}.png")));
            }
        }
        None => list.insert(0, entry.clone()),
    }
    write_cape_index(paths, &list)?;
    let mut out = entry;
    out["existed"] = json!(false);
    Ok(out)
}

pub fn cape_remove(paths: &Paths, id: &str) -> Result<(), String> {
    if !valid_skin_id(id) {
        return Err("Invalid cape".into());
    }
    let mut list = cape_index(paths);
    list.retain(|e| e["id"] != id);
    write_cape_index(paths, &list)?;
    let _ = std::fs::remove_file(paths.capes().join(format!("{id}.png")));
    Ok(())
}

pub fn cape_rename(paths: &Paths, id: &str, name: &str) -> Result<Value, String> {
    let mut list = cape_index(paths);
    let e = list.iter_mut().find(|e| e["id"] == id).ok_or("This cape is not in your library any more")?;
    e["name"] = json!(clean_skin_name(name));
    let out = e.clone();
    write_cape_index(paths, &list)?;
    Ok(out)
}

/// Capes of the account from `GET /minecraft/profile`: `[{ id, alias, active, url }]`.
/// Entries whose texture is not on Mojang's texture server are dropped.
pub fn parse_owned_capes(profile: &Value) -> Vec<Value> {
    let valid_id = |s: &str| !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    profile["capes"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|c| {
                    let id = c["id"].as_str().filter(|i| valid_id(i))?;
                    let url = c["url"].as_str()?;
                    let rest = url
                        .strip_prefix("https://textures.minecraft.net/")
                        .or_else(|| url.strip_prefix("http://textures.minecraft.net/"))?;
                    if rest.is_empty() || rest.contains(['?', '#', ' ']) {
                        return None;
                    }
                    let alias: String = c["alias"].as_str().unwrap_or("Cape").chars().filter(|c| !c.is_control()).take(40).collect();
                    Some(json!({ "id": id, "alias": alias, "active": c["state"] == "ACTIVE",
                                 "url": format!("https://textures.minecraft.net/{rest}") }))
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn valid_cape_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

// ---------------------------------------------------------------------------------------------
// in-game menu theme: a resource pack made from the launcher colours (night sky, logo, buttons)
// ---------------------------------------------------------------------------------------------

pub const MENU_PACK_NAME: &str = "NyxMenu";
/// Bump when the generated pictures change, so existing packs are rebuilt.
const MENU_PACK_VERSION: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgb(pub u8, pub u8, pub u8);

pub fn parse_hex(s: &str) -> Option<Rgb> {
    let h = s.strip_prefix('#')?;
    let h: String = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect() } else { h.to_string() };
    if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(&h, 16).ok()?;
    Some(Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t.clamp(0.0, 1.0)).round() as u8;
    Rgb(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

fn luminance(c: Rgb) -> f32 {
    (0.299 * c.0 as f32 + 0.587 * c.1 as f32 + 0.114 * c.2 as f32) / 255.0
}

#[derive(Clone, Copy, Debug)]
pub struct MenuColors {
    pub bg: Rgb,
    pub accent: Rgb,
}

/// The menu is always a night scene, so a light launcher background falls back to the dark default.
pub fn menu_colors(settings: &Value) -> MenuColors {
    let c = &settings["inGame"]["colors"];
    let bg = c["bg"].as_str().and_then(parse_hex).filter(|b| luminance(*b) < 0.35).unwrap_or(Rgb(13, 11, 20));
    let accent = c["accent"].as_str().and_then(parse_hex).unwrap_or(Rgb(139, 92, 246));
    MenuColors { bg, accent }
}

/// Per instance: "on" / "off", anything else follows the global switch.
pub fn menu_theme_enabled(settings: &Value, id: &str) -> bool {
    match settings["instances"][id]["menuTheme"].as_str() {
        Some("on") => true,
        Some("off") => false,
        _ => settings["inGame"]["menuTheme"].as_bool().unwrap_or(true),
    }
}

struct Canvas {
    w: usize,
    h: usize,
    px: Vec<[u8; 4]>,
}

impl Canvas {
    fn new(w: usize, h: usize, fill: [u8; 4]) -> Self {
        Canvas { w, h, px: vec![fill; w * h] }
    }
    fn set(&mut self, x: i64, y: i64, c: Rgb) {
        if x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h {
            self.px[y as usize * self.w + x as usize] = [c.0, c.1, c.2, 255];
        }
    }
    fn rgb(&self) -> Vec<u8> {
        self.px.iter().flat_map(|p| [p[0], p[1], p[2]]).collect()
    }
    fn rgba(&self) -> Vec<u8> {
        self.px.iter().flat_map(|p| *p).collect()
    }
}

fn write_png(path: &Path, w: usize, h: usize, rgba: bool, data: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    enc.set_color(if rgba { png::ColorType::Rgba } else { png::ColorType::Rgb });
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(data).map_err(|e| e.to_string())
}

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
}

/// Mountain line, seamless over the four side faces (2048 pixels all around).
fn horizon(x: f32) -> f32 {
    let t = x / 2048.0 * std::f32::consts::TAU;
    0.13 + 0.045 * (3.0 * t).sin() + 0.03 * (7.0 * t + 1.3).sin() + 0.018 * (17.0 * t + 0.4).sin()
}

/// One face of the panorama (0..=3 sides, 4 top, 5 bottom). Faces 0..=3 are cut from one 2048 px wide picture.
fn panorama_face(face: usize, c: MenuColors) -> Canvas {
    const N: usize = 512;
    let top = mix(c.bg, Rgb(0, 0, 0), 0.45);
    let low = mix(c.bg, c.accent, 0.38);
    let ground = mix(c.bg, Rgb(0, 0, 0), 0.6);
    let mut cv = Canvas::new(N, N, [0, 0, 0, 255]);
    let mut rng = Lcg(0x5eed + face as u64 * 977);
    for y in 0..N {
        let t = y as f32 / (N - 1) as f32;
        let sky = match face {
            4 => top,
            5 => ground,
            _ => mix(mix(top, low, t.powf(1.6)), c.accent, (-((t - 0.78) / 0.12).powi(2)).exp() * 0.28),
        };
        for x in 0..N {
            let mut col = sky;
            if face < 4 {
                let h = horizon((face * N + x) as f32);
                if t > 1.0 - h {
                    col = mix(ground, c.accent, 0.05 + 0.1 * (t - (1.0 - h)));
                }
            }
            cv.set(x as i64, y as i64, col);
        }
    }
    // stars: kept away from the edges, so the faces join without a seam
    let stars = if face == 5 { 0 } else { 90 };
    for _ in 0..stars {
        let x = 4 + rng.next() as usize % (N - 8);
        let y = 4 + rng.next() as usize % (if face < 4 { N * 62 / 100 } else { N - 8 });
        let b = 120 + rng.next() % 136;
        let tint = if rng.next() % 6 == 0 { c.accent } else { Rgb(255, 255, 255) };
        let star = mix(Rgb(0, 0, 0), tint, b as f32 / 255.0);
        let size = if rng.next() % 12 == 0 { 2 } else { 1 };
        for dy in 0..size {
            for dx in 0..size {
                let base = cv.px[(y + dy) * N + x + dx];
                let cur = Rgb(base[0], base[1], base[2]);
                let m = Rgb(cur.0.max(star.0), cur.1.max(star.1), cur.2.max(star.2));
                cv.set((x + dx) as i64, (y + dy) as i64, m);
            }
        }
    }
    cv
}

fn dist_segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 { 0.0 } else { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0) };
    let (cx, cy) = (a.0 + t * dx, a.1 + t * dy);
    ((p.0 - cx).powi(2) + (p.1 - cy).powi(2)).sqrt()
}

/// "NYX" built from thick lines, 256x64 like the game's logo texture (the logo itself uses the top 44 rows).
fn logo(c: MenuColors) -> Canvas {
    let (lw, lh, th) = (54.0_f32, 34.0_f32, 10.0_f32);
    let gap = 14.0;
    let ox = (256.0 - (3.0 * lw + 2.0 * gap)) / 2.0;
    let oy = 4.0;
    let letters: [Vec<((f32, f32), (f32, f32))>; 3] = [
        vec![((th / 2.0, 0.0), (th / 2.0, lh)), ((lw - th / 2.0, 0.0), (lw - th / 2.0, lh)), ((th / 2.0, 0.0), (lw - th / 2.0, lh))],
        vec![((th / 2.0, 0.0), (lw / 2.0, lh * 0.5)), ((lw - th / 2.0, 0.0), (lw / 2.0, lh * 0.5)), ((lw / 2.0, lh * 0.5), (lw / 2.0, lh))],
        vec![((th / 2.0, 0.0), (lw - th / 2.0, lh)), ((lw - th / 2.0, 0.0), (th / 2.0, lh))],
    ];
    let mut mask = vec![false; 256 * 64];
    for y in 0..64usize {
        for x in 0..256usize {
            let p = (x as f32 + 0.5, y as f32 + 0.5);
            for (k, segs) in letters.iter().enumerate() {
                let lx = ox + k as f32 * (lw + gap);
                let local = (p.0 - lx, p.1 - oy);
                if segs.iter().any(|(a, b)| dist_segment(local, *a, *b) <= th / 2.0) {
                    mask[y * 256 + x] = true;
                }
            }
        }
    }
    let at = |x: i64, y: i64| x >= 0 && y >= 0 && x < 256 && y < 64 && mask[y as usize * 256 + x as usize];
    let mut cv = Canvas::new(256, 64, [0, 0, 0, 0]);
    let shadow = mix(c.bg, Rgb(0, 0, 0), 0.7);
    for y in 0..64i64 {
        for x in 0..256i64 {
            if at(x - 3, y - 3) && !at(x, y) {
                cv.set(x, y, shadow);
            }
        }
    }
    for y in 0..64i64 {
        for x in 0..256i64 {
            if at(x, y) {
                let col = if !at(x, y - 1) { mix(c.accent, Rgb(255, 255, 255), 0.4) } else if !at(x, y + 1) { mix(c.accent, Rgb(0, 0, 0), 0.35) } else { c.accent };
                cv.set(x, y, col);
            }
        }
    }
    cv
}

/// A thin glowing line instead of the "Java Edition" text (128x16).
fn edition(c: MenuColors) -> Canvas {
    let mut cv = Canvas::new(128, 16, [0, 0, 0, 0]);
    for x in 12..116i64 {
        let fade = 1.0 - ((x as f32 - 64.0).abs() / 52.0).powi(2);
        let col = mix(c.bg, mix(c.accent, Rgb(255, 255, 255), 0.5), fade);
        cv.set(x, 7, col);
        cv.set(x, 8, mix(c.bg, c.accent, fade * 0.6));
    }
    cv
}

/// Button sprite (200x20, nine-slice with a 3 px border). `state`: 0 normal, 1 hovered, 2 disabled.
fn button(state: u8, c: MenuColors) -> Canvas {
    let base = mix(Rgb(16, 14, 24), c.accent, 0.2);
    let (fill, edge) = match state {
        1 => (mix(Rgb(16, 14, 24), c.accent, 0.55), mix(c.accent, Rgb(255, 255, 255), 0.35)),
        2 => (mix(Rgb(16, 14, 24), c.accent, 0.06), mix(Rgb(16, 14, 24), c.accent, 0.18)),
        _ => (base, mix(Rgb(16, 14, 24), c.accent, 0.6)),
    };
    let mut cv = Canvas::new(200, 20, [0, 0, 0, 0]);
    for y in 0..20i64 {
        for x in 0..200i64 {
            if (x == 0 || x == 199) && (y == 0 || y == 19) {
                continue; // rounded corners
            }
            let border = x == 0 || x == 199 || y == 0 || y == 19;
            let col = if border { edge } else if y == 1 { mix(fill, Rgb(255, 255, 255), 0.08) } else if y == 18 { mix(fill, Rgb(0, 0, 0), 0.25) } else { fill };
            cv.set(x, y, col);
        }
    }
    cv
}

/// Writes the resource pack folder. Returns false when it was already up to date.
pub fn write_menu_pack(dir: &Path, c: MenuColors) -> Result<bool, String> {
    let stamp = format!("v{MENU_PACK_VERSION} {:?} {:?}", c.bg, c.accent);
    let stamp_file = dir.join(".nyx-theme");
    if std::fs::read_to_string(&stamp_file).map(|s| s == stamp).unwrap_or(false) && dir.join("pack.mcmeta").exists() {
        return Ok(false);
    }
    let tex = dir.join("assets/minecraft/textures/gui");
    // Minecraft 1.21.9 and newer (26.x) read `min_format` / `max_format`; `pack_format` + `supported_formats`
    // stay for 1.20.2 - 1.21.8, which do not know the new fields.
    let mcmeta = json!({ "pack": {
        "description": "Nyx menu theme (made by the launcher)",
        "pack_format": 34,
        "supported_formats": [15, 1000],
        "min_format": 15,
        "max_format": 1000
    } });
    write_atomic(&dir.join("pack.mcmeta"), &serde_json::to_vec_pretty(&mcmeta).map_err(|e| e.to_string())?)?;
    for face in 0..6 {
        let cv = panorama_face(face, c);
        write_png(&tex.join(format!("title/background/panorama_{face}.png")), 512, 512, false, &cv.rgb())?;
    }
    write_png(&tex.join("title/minecraft.png"), 256, 64, true, &logo(c).rgba())?;
    write_png(&tex.join("title/edition.png"), 128, 16, true, &edition(c).rgba())?;
    let nine = json!({ "gui": { "scaling": { "type": "nine_slice", "width": 200, "height": 20, "border": 3 } } });
    for (name, state) in [("button", 0u8), ("button_highlighted", 1), ("button_disabled", 2)] {
        write_png(&tex.join(format!("sprites/widget/{name}.png")), 200, 20, true, &button(state, c).rgba())?;
        write_atomic(&tex.join(format!("sprites/widget/{name}.png.mcmeta")), nine.to_string().as_bytes())?;
    }
    // tiled background of the option screens and the lines above and below their lists
    let mut tile = Canvas::new(16, 16, [0, 0, 0, 255]);
    let mut rng = Lcg(7);
    for y in 0..16 {
        for x in 0..16 {
            tile.set(x, y, mix(mix(c.bg, Rgb(0, 0, 0), 0.5), c.accent, 0.03 + (rng.next() % 100) as f32 / 4000.0));
        }
    }
    write_png(&tex.join("menu_background.png"), 16, 16, false, &tile.rgb())?;
    for name in ["header_separator", "footer_separator"] {
        let mut sep = Canvas::new(32, 2, [0, 0, 0, 255]);
        for x in 0..32 {
            sep.set(x, 0, mix(c.bg, c.accent, 0.25));
            sep.set(x, 1, c.accent);
        }
        write_png(&tex.join(format!("{name}.png")), 32, 2, false, &sep.rgb())?;
    }
    write_atomic(&stamp_file, stamp.as_bytes())?;
    Ok(true)
}

/// Changes one JSON list line of options.txt (`key:["a","b"]`). Returns false when the line could not be understood.
fn edit_pack_list(lines: &mut Vec<String>, key: &str, id: &str, on: bool, after_vanilla: bool) -> bool {
    let prefix = format!("{key}:");
    match lines.iter().position(|l| l.starts_with(&prefix)) {
        Some(i) => {
            let Ok(mut list) = serde_json::from_str::<Vec<String>>(&lines[i][prefix.len()..]) else {
                return false;
            };
            let has = list.iter().any(|p| p == id);
            if on && !has {
                let at = if after_vanilla && list.first().map(String::as_str) == Some("vanilla") { 1 } else if after_vanilla { 0 } else { list.len() };
                list.insert(at, id.to_string());
            } else if !on && has {
                list.retain(|p| p != id);
            } else {
                return true;
            }
            lines[i] = format!("{prefix}{}", serde_json::to_string(&list).unwrap_or_default());
        }
        None if on => {
            let list = if after_vanilla { vec!["vanilla".to_string(), id.to_string()] } else { vec![id.to_string()] };
            lines.push(format!("{prefix}{}", serde_json::to_string(&list).unwrap_or_default()));
        }
        None => {}
    }
    true
}

/// Adds or removes the pack in options.txt and keeps every other line.
/// - `resourcePacks`: the pack goes right after "vanilla", so a user's own packs stay on top.
/// - `incompatibleResourcePacks`: Minecraft drops a pack from `resourcePacks` at start when it thinks the pack
///   is for another game version, unless the pack is also listed here. That list is only for packs the game
///   sees as incompatible: when a pack is compatible AND listed here, the game removes it from the list and
///   does NOT select the pack for that start (the pack stays off, every start). So `flag_incompatible` must be
///   true only for versions that really see the pack as incompatible (see `needs_incompatible_flag`);
///   otherwise the entry is removed.
pub fn set_menu_pack_enabled(options: &str, on: bool, flag_incompatible: bool) -> String {
    let id = format!("file/{MENU_PACK_NAME}");
    let mut lines: Vec<String> = options.lines().map(String::from).collect();
    let before = lines.clone();
    let ok = edit_pack_list(&mut lines, "resourcePacks", &id, on, true);
    if !ok {
        return options.to_string(); // not understood: leave the file alone
    }
    if !edit_pack_list(&mut lines, "incompatibleResourcePacks", &id, on && flag_incompatible, false) {
        lines = before.iter().map(|l| l.to_string()).collect();
        edit_pack_list(&mut lines, "resourcePacks", &id, on, true);
    }
    if lines == before {
        return options.to_string();
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// Minecraft before 1.20.2 does not know `supported_formats` / `min_format`, so it sees the pack (format 34)
/// as made for another version and only keeps it when it is listed as incompatible.
/// 1.20.2 and newer (including 26.x and snapshots) see the pack as compatible: there it must NOT be listed.
pub fn needs_incompatible_flag(mc_version: &str) -> bool {
    let mut parts = mc_version.split('.');
    if parts.next() != Some("1") {
        return false;
    }
    let Some(minor) = parts.next().and_then(|m| m.parse::<u32>().ok()) else {
        return false;
    };
    let patch = parts
        .next()
        .and_then(|p| p.split(|c: char| !c.is_ascii_digit()).next().and_then(|d| d.parse::<u32>().ok()))
        .unwrap_or(0);
    minor < 20 || (minor == 20 && patch < 2)
}

/// Called before the game starts: builds the pack when needed and switches it on or off for this instance.
pub fn apply_menu_theme(game_dir: &Path, settings: &Value, instance_id: &str, mc_version: &str) -> Result<(), String> {
    let on = menu_theme_enabled(settings, instance_id);
    let options = game_dir.join("options.txt");
    let old = std::fs::read_to_string(&options).unwrap_or_default();
    if on {
        write_menu_pack(&game_dir.join("resourcepacks").join(MENU_PACK_NAME), menu_colors(settings))?;
    }
    let new = set_menu_pack_enabled(&old, on, needs_incompatible_flag(mc_version));
    if new != old {
        std::fs::create_dir_all(game_dir).map_err(|e| e.to_string())?;
        write_atomic(&options, new.as_bytes())?;
    }
    Ok(())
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

// ---------------------------------------------------------------------------------------------
// import settings and files from another instance
// ---------------------------------------------------------------------------------------------

/// What can be copied from one instance to another: key -> paths inside the game folder.
pub const IMPORT_CATEGORIES: &[(&str, &[&str])] = &[
    ("options", &["options.txt", "optionsof.txt"]),
    ("servers", &["servers.dat"]),
    ("resourcepacks", &["resourcepacks"]),
    ("shaders", &["shaderpacks", "optionsshaders.txt"]),
    ("config", &["config"]),
    ("mods", &["mods"]),
    ("saves", &["saves"]),
];

fn import_paths(key: &str) -> Option<&'static [&'static str]> {
    IMPORT_CATEGORIES.iter().find(|(k, _)| *k == key).map(|(_, p)| *p)
}

/// Never copied: the lock file of a world and the theme pack, which Nyx makes for every instance itself.
fn import_skipped(name: &str) -> bool {
    name == "session.lock" || name == MENU_PACK_NAME
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CopyStats {
    pub files: u64,
    pub bytes: u64,
}

fn walk_stats(path: &Path, st: &mut CopyStats) {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return };
    if meta.file_type().is_symlink() {
        return;
    }
    if meta.is_file() {
        st.files += 1;
        st.bytes += meta.len();
    } else if meta.is_dir() {
        if let Ok(rd) = std::fs::read_dir(path) {
            for e in rd.flatten() {
                if !import_skipped(&e.file_name().to_string_lossy()) {
                    walk_stats(&e.path(), st);
                }
            }
        }
    }
}

/// Copies a file or a folder. Same names are replaced, everything else in the target stays. Symlinks are skipped.
pub fn copy_tree(src: &Path, dst: &Path, st: &mut CopyStats) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(src).map_err(|e| format!("{}: {e}", src.display()))?;
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    if meta.is_dir() {
        std::fs::create_dir_all(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
        for e in std::fs::read_dir(src).map_err(|e| format!("{}: {e}", src.display()))?.flatten() {
            let name = e.file_name();
            if !import_skipped(&name.to_string_lossy()) {
                copy_tree(&e.path(), &dst.join(&name), st)?;
            }
        }
    } else if meta.is_file() {
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::copy(src, dst).map_err(|e| format!("{}: {e}", dst.display()))?;
        st.files += 1;
        st.bytes += meta.len();
    }
    Ok(())
}

/// What the other instance has, for the preview: one entry per category with file count and size.
pub fn import_preview(from: &Path) -> Vec<Value> {
    IMPORT_CATEGORIES
        .iter()
        .map(|(key, paths)| {
            let mut st = CopyStats::default();
            for rel in paths.iter() {
                walk_stats(&from.join(rel), &mut st);
            }
            json!({ "key": key, "present": st.files > 0, "files": st.files, "bytes": st.bytes })
        })
        .collect()
}

/// Copies the chosen categories from one game folder into another.
/// A single file that gets replaced (options.txt, servers.dat ...) is kept next to it as `<name>.bak`.
pub fn import_from_instance(from: &Path, to: &Path, categories: &[String]) -> Result<CopyStats, String> {
    if from == to {
        return Err("Choose another instance".into());
    }
    for key in categories {
        if import_paths(key).is_none() {
            return Err(format!("Unknown category: {key}"));
        }
    }
    let mut st = CopyStats::default();
    for key in categories {
        for rel in import_paths(key).unwrap_or(&[]) {
            let src = from.join(rel);
            if !src.exists() {
                continue;
            }
            let dst = to.join(rel);
            if src.is_file() && dst.is_file() {
                let mut bak = dst.clone().into_os_string();
                bak.push(".bak");
                let _ = std::fs::copy(&dst, &bak);
            }
            copy_tree(&src, &dst, &mut st)?;
        }
    }
    Ok(st)
}

/// Categories that can be synced automatically. Mods and worlds are only copied by hand:
/// mods depend on the exact Minecraft version and loader, worlds are big and easy to overwrite.
pub const SYNC_CATEGORIES: &[&str] = &["options", "servers", "resourcepacks", "shaders", "config"];

/// What `instanceSync` in settings.json asks for: copy these categories from `source` into other instances.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncPlan {
    pub source: String,
    pub categories: Vec<String>,
}

/// `None` when syncing is off (no source instance or nothing chosen).
/// `skip_config` leaves the mod settings out, so a modpack keeps the config it ships with.
pub fn sync_plan(doc: &Value, skip_config: bool) -> Option<SyncPlan> {
    let s = &doc["instanceSync"];
    let source = s["source"].as_str()?.trim().to_string();
    if source.is_empty() {
        return None;
    }
    let chosen = s["categories"].as_array()?;
    let categories: Vec<String> = SYNC_CATEGORIES
        .iter()
        .filter(|k| !(skip_config && **k == "config"))
        .filter(|k| chosen.iter().any(|c| c.as_str() == Some(**k)))
        .map(|k| k.to_string())
        .collect();
    if categories.is_empty() {
        return None;
    }
    Some(SyncPlan { source, categories })
}

/// Whether every start of an instance first takes over the synced settings.
pub fn sync_before_launch(doc: &Value) -> bool {
    doc["instanceSync"]["beforeLaunch"].as_bool().unwrap_or(false)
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
    fn theme_effects_are_optional_and_clamped() {
        // a theme file from before the effects existed still loads, with neutral effects
        let old = clean_theme(&theme("old")).unwrap();
        assert_eq!(old["effects"]["shadow"], "none");
        assert_eq!(old["effects"]["borderWidth"], 1.0);
        let mut t = theme("fx");
        t["effects"] = json!({ "shadow": "strong", "borderWidth": 9, "glassBlur": -4, "gradients": 55.4, "junk": true });
        let c = clean_theme(&t).unwrap();
        assert_eq!(c["effects"]["shadow"], "strong");
        assert_eq!(c["effects"]["borderWidth"], 3.0);
        assert_eq!(c["effects"]["glassBlur"], 0.0);
        assert_eq!(c["effects"]["gradients"], 55.0);
        assert!(c["effects"].get("junk").is_none());
        t["effects"]["shadow"] = json!("evil");
        assert_eq!(clean_theme(&t).unwrap()["effects"]["shadow"], "none");
    }

    #[test]
    fn new_settings_get_defaults_and_keep_user_values() {
        let mut v = defaults();
        v["appearance"].as_object_mut().unwrap().remove("customCss");
        v["appearance"].as_object_mut().unwrap().remove("schedule");
        v["sidebar"].as_object_mut().unwrap().remove("position");
        v.as_object_mut().unwrap().remove("sounds");
        v["appearance"]["borderWidth"] = json!(3);
        let m = merge_defaults(&v, &defaults());
        assert_eq!(m["appearance"]["customCss"], "");
        assert_eq!(m["appearance"]["schedule"]["from"], "07:00");
        assert_eq!(m["sidebar"]["position"], "left");
        assert_eq!(m["sounds"]["click"]["kind"], "none");
        assert_eq!(m["appearance"]["borderWidth"], 3);
    }

    #[test]
    fn sounds_import_read_and_prune() {
        let p = tmp("sounds");
        let src = p.root.join("ding.wav");
        std::fs::write(&src, b"RIFFfake").unwrap();
        let name = import_sound(&p, &src).unwrap();
        assert!(name.starts_with("snd-") && name.ends_with(".wav"));
        assert_eq!(import_sound(&p, &src).unwrap(), name); // same content, same file
        assert!(sound_data_url(&p, &name).unwrap().starts_with("data:audio/wav;base64,"));
        assert!(sound_data_url(&p, "../x.wav").is_err());
        let txt = p.root.join("a.txt");
        std::fs::write(&txt, b"x").unwrap();
        assert!(import_sound(&p, &txt).is_err());
        prune_sounds(&p, &["other.wav".to_string()]);
        assert!(sound_data_url(&p, &name).is_err());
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
    fn server_is_read_from_log() {
        let log = "[12:00:01] [Render thread/INFO]: Connecting to mc.example.net, 25565\n[12:05:00] [Render thread/INFO]: Connecting to play.test.org, 25570\n";
        assert_eq!(last_server_from_log(log).as_deref(), Some("play.test.org:25570"));
        assert_eq!(last_server_from_log("Loading world\n"), None);
    }

    #[test]
    fn sessions_are_recorded_and_capped() {
        let p = tmp("sessions");
        record_session(&p, "a", 100, 60, Some("Welt 1"), None);
        record_session(&p, "a", 200, 0, None, None); // ignored
        record_session(&p, "b", 300, 30, None, Some("mc.example.net"));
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

    const DEFAULTS_DIR_SLIM: [(&str, &[u8]); 4] = [
        ("alex", include_bytes!("../ui/skins/default/alex.png")),
        ("efe", include_bytes!("../ui/skins/default/efe.png")),
        ("makena", include_bytes!("../ui/skins/default/makena.png")),
        ("noor", include_bytes!("../ui/skins/default/noor.png")),
    ];
    const DEFAULTS_DIR_WIDE: [(&str, &[u8]); 5] = [
        ("steve", include_bytes!("../ui/skins/default/steve.png")),
        ("ari", include_bytes!("../ui/skins/default/ari.png")),
        ("kai", include_bytes!("../ui/skins/default/kai.png")),
        ("sunny", include_bytes!("../ui/skins/default/sunny.png")),
        ("zuri", include_bytes!("../ui/skins/default/zuri.png")),
    ];

    #[test]
    fn slim_detection_on_the_default_skins() {
        for (n, b) in DEFAULTS_DIR_SLIM {
            assert!(check_skin_png(b).is_ok(), "{n}");
            assert_eq!(detect_slim(b), Some(true), "{n} should be slim");
        }
        for (n, b) in DEFAULTS_DIR_WIDE {
            assert_eq!(detect_slim(b), Some(false), "{n} should be classic");
        }
    }

    #[test]
    fn skin_library_add_dedupe_update_remove() {
        let p = tmp("skinlib");
        let alex = DEFAULTS_DIR_SLIM[0].1;
        let steve = DEFAULTS_DIR_WIDE[0].1;
        let a = skin_add(&p, alex, "  My Alex ", None, "upload").unwrap();
        assert_eq!(a["variant"], "slim");
        assert_eq!(a["existed"], false);
        let again = skin_add(&p, alex, "other name", None, "upload").unwrap();
        assert_eq!(again["existed"], true);
        assert_eq!(again["id"], a["id"]);
        skin_add(&p, steve, "Steve", Some("slim"), "stolen").unwrap();
        let list = skins_list(&p);
        assert_eq!(list.len(), 2);
        assert!(list[0]["image"].as_str().unwrap().starts_with("data:image/png;base64,"));
        let id = a["id"].as_str().unwrap().to_string();
        assert!(skin_update(&p, &id, Some("Renamed"), Some("classic")).is_ok());
        assert!(skin_update(&p, &id, None, Some("weird")).is_err());
        skin_touch(&p, &id);
        let (bytes, variant) = skin_bytes(&p, &id).unwrap();
        assert_eq!(bytes, alex);
        assert_eq!(variant, "classic");
        assert!(skin_bytes(&p, "../../etc/passwd").is_err());
        skin_remove(&p, &id).unwrap();
        assert_eq!(skins_list(&p).len(), 1);
        assert!(skin_add(&p, b"not a png", "x", None, "upload").is_err());
    }

    #[test]
    fn texture_profile_parsing() {
        let tex = |url: &str, model: Option<&str>| {
            let mut skin = json!({ "url": url });
            if let Some(m) = model { skin["metadata"] = json!({ "model": m }); }
            let doc = json!({ "textures": { "SKIN": skin } }).to_string();
            json!({ "properties": [ { "name": "textures", "value": B64.encode(doc) } ] })
        };
        let (url, slim) = parse_texture_profile(&tex("http://textures.minecraft.net/texture/abc123", Some("slim"))).unwrap();
        assert_eq!(url, "https://textures.minecraft.net/texture/abc123");
        assert!(slim);
        assert!(!parse_texture_profile(&tex("https://textures.minecraft.net/texture/x", None)).unwrap().1);
        assert!(parse_texture_profile(&tex("https://evil.example/texture/x", None)).is_err());
        assert!(parse_texture_profile(&tex("https://textures.minecraft.net/texture/x?a=b", None)).is_err());
        assert!(parse_texture_profile(&json!({ "properties": [] })).is_err());
        assert!(valid_player_name("Crqzy_Cat") && !valid_player_name("a b") && !valid_player_name("") && !valid_player_name("waytoolongplayername"));
    }

    #[test]
    fn fnv_matches_known_value() {
        assert_eq!(fnv64(b""), 0xcbf29ce484222325);
        assert_eq!(fnv64(b"a"), 0xaf63dc4c8601ec8c);
    }

    fn cape_png(w: u32, h: u32, salt: u8) -> Vec<u8> {
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
        png.extend_from_slice(&w.to_be_bytes());
        png.extend_from_slice(&h.to_be_bytes());
        png.extend_from_slice(&[salt; 20]);
        png
    }

    #[test]
    fn cape_library() {
        let p = tmp("capelib");
        assert!(check_cape_png(&cape_png(64, 32, 0)).is_ok());
        assert!(check_cape_png(&cape_png(64, 64, 0)).is_err());
        assert!(check_cape_png(b"nope").is_err());
        let a = cape_add(&p, &cape_png(64, 32, 1), "First", None).unwrap();
        assert_eq!(a["existed"], false);
        assert_eq!(cape_add(&p, &cape_png(64, 32, 1), "dup", None).unwrap()["existed"], true);
        let b = cape_add(&p, &cape_png(64, 32, 2), "Second", None).unwrap();
        assert_eq!(capes_list(&p).len(), 2);
        // editing swaps in place: same position, same date, old file gone
        let a_id = a["id"].as_str().unwrap().to_string();
        let edited = cape_add(&p, &cape_png(64, 32, 3), "First v2", Some(&a_id)).unwrap();
        let list = capes_list(&p);
        assert_eq!(list.len(), 2);
        assert_eq!(list[1]["id"], edited["id"]);
        assert_eq!(list[1]["added"], a["added"]);
        assert!(cape_bytes(&p, &a_id).is_err());
        assert!(cape_rename(&p, b["id"].as_str().unwrap(), "Renamed").is_ok());
        cape_remove(&p, b["id"].as_str().unwrap()).unwrap();
        assert_eq!(capes_list(&p).len(), 1);
        assert!(cape_bytes(&p, "../x").is_err());
    }

    #[test]
    fn owned_capes_parsing() {
        let profile = json!({ "capes": [
            { "id": "11111111-2222-3333-4444-555555555555", "state": "ACTIVE", "url": "http://textures.minecraft.net/texture/aaa", "alias": "Migrator" },
            { "id": "22222222-2222-3333-4444-555555555555", "state": "INACTIVE", "url": "https://textures.minecraft.net/texture/bbb" },
            { "id": "bad id", "state": "INACTIVE", "url": "https://textures.minecraft.net/texture/ccc" },
            { "id": "33333333-2222-3333-4444-555555555555", "state": "INACTIVE", "url": "https://evil.example/texture/ddd" }
        ] });
        let list = parse_owned_capes(&profile);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0]["active"], true);
        assert_eq!(list[0]["url"], "https://textures.minecraft.net/texture/aaa");
        assert_eq!(list[1]["alias"], "Cape");
        assert!(parse_owned_capes(&json!({})).is_empty());
        assert!(valid_cape_id("11111111-2222") && !valid_cape_id("a\"b") && !valid_cape_id(""));
    }

    fn png_size(p: &Path) -> (u32, u32) {
        let b = std::fs::read(p).unwrap();
        (u32::from_be_bytes([b[16], b[17], b[18], b[19]]), u32::from_be_bytes([b[20], b[21], b[22], b[23]]))
    }

    #[test]
    fn menu_pack_is_generated_once() {
        let p = tmp("menupack");
        let dir = p.root.join("NyxMenu");
        let c = menu_colors(&defaults());
        assert!(write_menu_pack(&dir, c).unwrap());
        let tex = dir.join("assets/minecraft/textures/gui");
        for f in 0..6 {
            assert_eq!(png_size(&tex.join(format!("title/background/panorama_{f}.png"))), (512, 512));
        }
        assert_eq!(png_size(&tex.join("title/minecraft.png")), (256, 64));
        assert_eq!(png_size(&tex.join("title/edition.png")), (128, 16));
        for n in ["button", "button_highlighted", "button_disabled"] {
            assert_eq!(png_size(&tex.join(format!("sprites/widget/{n}.png"))), (200, 20));
            assert!(tex.join(format!("sprites/widget/{n}.png.mcmeta")).exists());
        }
        assert_eq!(png_size(&tex.join("menu_background.png")), (16, 16));
        let meta: Value = serde_json::from_slice(&std::fs::read(dir.join("pack.mcmeta")).unwrap()).unwrap();
        assert!(meta["pack"]["pack_format"].is_number());
        assert!(meta["pack"]["min_format"].is_number() && meta["pack"]["max_format"].is_number());
        // nothing changed: nothing is rewritten; other colours: rebuilt
        assert!(!write_menu_pack(&dir, c).unwrap());
        let mut other = defaults();
        other["inGame"]["colors"]["accent"] = json!("#22c55e");
        assert!(write_menu_pack(&dir, menu_colors(&other)).unwrap());
    }

    #[test]
    fn panorama_sides_join_without_a_seam() {
        let c = menu_colors(&defaults());
        let a = panorama_face(0, c);
        let b = panorama_face(1, c);
        // right edge of face 0 and left edge of face 1 are next to each other in the picture
        for y in (0..512).step_by(7) {
            let l = a.px[y * 512 + 511];
            let r = b.px[y * 512];
            for k in 0..3 {
                assert!((l[k] as i32 - r[k] as i32).abs() <= 30, "seam at y={y}");
            }
        }
        // the last face connects to the first one
        let d = panorama_face(3, c);
        for y in (0..512).step_by(11) {
            let l = d.px[y * 512 + 511];
            let r = a.px[y * 512];
            for k in 0..3 {
                assert!((l[k] as i32 - r[k] as i32).abs() <= 30, "wrap seam at y={y}");
            }
        }
    }

    #[test]
    fn menu_theme_switch_per_instance() {
        let mut s = defaults();
        assert!(menu_theme_enabled(&s, "a")); // on by default
        s["inGame"]["menuTheme"] = json!(false);
        assert!(!menu_theme_enabled(&s, "a"));
        s["inGame"]["menuTheme"] = json!(true);
        assert!(menu_theme_enabled(&s, "a"));
        s["instances"]["a"] = json!({ "menuTheme": "off" });
        assert!(!menu_theme_enabled(&s, "a"));
        s["inGame"]["menuTheme"] = json!(false);
        s["instances"]["b"] = json!({ "menuTheme": "on" });
        assert!(menu_theme_enabled(&s, "b"));
        // a light launcher background must not make the night scene bright
        s["inGame"]["colors"]["bg"] = json!("#ffffff");
        assert_eq!(menu_colors(&s).bg, Rgb(13, 11, 20));
        assert_eq!(parse_hex("#0af"), Some(Rgb(0, 170, 255)));
        assert_eq!(parse_hex("red"), None);
    }

    #[test]
    fn options_txt_resource_pack_line() {
        let id = "file/NyxMenu";
        // old game versions: both lists are written, the pack is also marked as "incompatible" so the game keeps it
        assert_eq!(
            set_menu_pack_enabled("", true, true),
            format!("resourcePacks:[\"vanilla\",\"{id}\"]\nincompatibleResourcePacks:[\"{id}\"]\n")
        );
        assert_eq!(set_menu_pack_enabled("", false, true), "");
        // inserted behind vanilla, other packs and other lines stay
        let src = "fov:70.0\nresourcePacks:[\"vanilla\",\"file/Mine.zip\"]\nincompatibleResourcePacks:[\"file/Old.zip\"]\nlang:de_de\n";
        let out = set_menu_pack_enabled(src, true, true);
        assert!(out.contains(&format!("resourcePacks:[\"vanilla\",\"{id}\",\"file/Mine.zip\"]")));
        assert!(out.contains(&format!("incompatibleResourcePacks:[\"file/Old.zip\",\"{id}\"]")));
        assert!(out.contains("fov:70.0") && out.contains("lang:de_de"));
        // already there: untouched (the user may have moved it)
        assert_eq!(set_menu_pack_enabled(&out, true, true), out);
        // switching off removes only this pack, from both lists
        let off = set_menu_pack_enabled(&out, false, true);
        assert!(off.contains("resourcePacks:[\"vanilla\",\"file/Mine.zip\"]") && off.contains("incompatibleResourcePacks:[\"file/Old.zip\"]"));
        assert!(!off.contains(id));
        // only resourcePacks exists: the other line is added
        let only = set_menu_pack_enabled("resourcePacks:[\"vanilla\"]\n", true, true);
        assert!(only.contains("incompatibleResourcePacks:[\"file/NyxMenu\"]"));
        // a line we do not understand is not touched
        // new game versions: the pack must not be in the incompatible list (the game would then leave it unselected)
        let new_only = set_menu_pack_enabled("fov:70.0\n", true, false);
        assert_eq!(new_only, format!("fov:70.0\nresourcePacks:[\"vanilla\",\"{id}\"]\n"));
        let had = format!("resourcePacks:[\"vanilla\",\"{id}\"]\nincompatibleResourcePacks:[\"file/Old.zip\",\"{id}\"]\n");
        assert_eq!(
            set_menu_pack_enabled(&had, true, false),
            format!("resourcePacks:[\"vanilla\",\"{id}\"]\nincompatibleResourcePacks:[\"file/Old.zip\"]\n")
        );
        // a line we do not understand is not touched
        assert_eq!(set_menu_pack_enabled("resourcePacks:oops\n", true, true), "resourcePacks:oops\n");
        assert_eq!(set_menu_pack_enabled("resourcePacks:[\"vanilla\"]\nincompatibleResourcePacks:oops\n", true, true), "resourcePacks:[\"vanilla\",\"file/NyxMenu\"]\nincompatibleResourcePacks:oops\n");
    }

    #[test]
    fn incompatible_flag_only_for_old_versions() {
        assert!(needs_incompatible_flag("1.19.4") && needs_incompatible_flag("1.20") && needs_incompatible_flag("1.20.1"));
        assert!(needs_incompatible_flag("1.20.1-pre1") && needs_incompatible_flag("1.8.9"));
        for v in ["1.20.2", "1.21.1", "1.21.11", "26.3", "26.3.1", "24w14a", "1.20.2-rc1", "b1.7.3", ""] {
            assert!(!needs_incompatible_flag(v), "{v}");
        }
    }

    #[test]
    fn apply_menu_theme_writes_pack_and_options() {
        let p = tmp("applymenu");
        let game = p.root.join("game");
        let mut s = defaults();
        s["inGame"]["menuTheme"] = json!(true);
        apply_menu_theme(&game, &s, "a", "26.3").unwrap();
        assert!(game.join("resourcepacks/NyxMenu/pack.mcmeta").exists());
        let opts = std::fs::read_to_string(game.join("options.txt")).unwrap();
        assert!(opts.contains("file/NyxMenu"));
        assert!(!opts.contains("incompatibleResourcePacks")); // 26.3 sees the pack as compatible
        s["inGame"]["menuTheme"] = json!(false);
        apply_menu_theme(&game, &s, "a", "26.3").unwrap();
        assert!(!std::fs::read_to_string(game.join("options.txt")).unwrap().contains("file/NyxMenu"));
        // off and no options.txt yet: nothing is created
        let other = p.root.join("other");
        apply_menu_theme(&other, &s, "a", "26.3").unwrap();
        assert!(!other.exists());
    }

    #[test]
    fn import_between_instances() {
        let p = tmp("importinst");
        let a = p.root.join("a");
        let b = p.root.join("b");
        let put = |path: std::path::PathBuf, text: &str| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        put(a.join("options.txt"), "fov:90\n");
        put(a.join("servers.dat"), "srv");
        put(a.join("config/mod.toml"), "new");
        put(a.join("resourcepacks/Cool.zip"), "zip");
        put(a.join("resourcepacks/NyxMenu/pack.mcmeta"), "theme"); // made by Nyx: not copied
        put(a.join("saves/World/level.dat"), "lvl");
        put(a.join("saves/World/session.lock"), "lock"); // not copied
        put(b.join("options.txt"), "fov:70\n");
        put(b.join("config/mod.toml"), "old");
        put(b.join("config/other.toml"), "stays");

        // the preview counts only what is really there
        let pre = import_preview(&a);
        let get = |k: &str| pre.iter().find(|v| v["key"] == k).unwrap().clone();
        assert_eq!(get("options")["present"], true);
        assert_eq!(get("resourcepacks")["files"], 1);
        assert_eq!(get("saves")["files"], 1);
        assert_eq!(get("mods")["present"], false);

        let all: Vec<String> = ["options", "config", "resourcepacks", "saves", "mods"].iter().map(|s| s.to_string()).collect();
        let st = import_from_instance(&a, &b, &all).unwrap();
        assert_eq!(st.files, 4);
        assert_eq!(std::fs::read_to_string(b.join("options.txt")).unwrap(), "fov:90\n");
        assert_eq!(std::fs::read_to_string(b.join("options.txt.bak")).unwrap(), "fov:70\n"); // the old file is kept
        assert_eq!(std::fs::read_to_string(b.join("config/mod.toml")).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(b.join("config/other.toml")).unwrap(), "stays");
        assert!(b.join("resourcepacks/Cool.zip").exists() && !b.join("resourcepacks/NyxMenu").exists());
        assert!(b.join("saves/World/level.dat").exists() && !b.join("saves/World/session.lock").exists());
        assert!(!b.join("servers.dat").exists() && !b.join("mods").exists()); // not chosen / not there

        assert!(import_from_instance(&a, &a, &["options".to_string()]).is_err());
        assert!(import_from_instance(&a, &b, &["../etc".to_string()]).is_err());
    }

    #[test]
    fn options_txt_patching() {
        let out = patch_options_txt("fov:70.0\nfullscreen:false\n", &[("fullscreen", "true".into()), ("overrideWidth", "1280".into())]);
        assert!(out.contains("fov:70.0"));
        assert!(out.contains("fullscreen:true"));
        assert!(!out.contains("fullscreen:false"));
        assert!(out.contains("overrideWidth:1280"));
    }

    #[test]
    fn sync_plan_needs_a_source_and_known_categories() {
        let mut d = defaults();
        assert_eq!(sync_plan(&d, false), None);
        d["instanceSync"]["source"] = json!("main");
        d["instanceSync"]["categories"] = json!(["options", "mods", "saves", "config"]);
        let p = sync_plan(&d, false).unwrap();
        assert_eq!(p.source, "main");
        assert_eq!(p.categories, vec!["options", "config"]);
        assert_eq!(sync_plan(&d, true).unwrap().categories, vec!["options"]);
        d["instanceSync"]["categories"] = json!([]);
        assert_eq!(sync_plan(&d, false), None);
    }
}
