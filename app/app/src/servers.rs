//! Local Minecraft servers: Nyx downloads the server software, finds or installs a matching Java and runs the server
//! as a normal process on this PC.
//!
//! Layout (below the folder the app passes in, `<root>`):
//!   * `<root>/servers/<id>/server.json`   what Nyx knows about the server (name, software, version, memory, ...)
//!   * `<root>/servers/<id>/data/`         the real server folder (server.jar, world, plugins, server.properties, ...)
//!   * `<root>/runtimes/java-<major>/`     Java runtimes that Nyx downloaded itself (Eclipse Temurin)
//!
//! This file does not depend on Tauri: events go through the `Emit` callback.
//! Events: `server-status` {id, state, players, ...}, `server-log` {id, line}, `server-progress` {id, done, total, label},
//! `server-backup` {id, state: start|done|error|restored, ...}.
//! States: stopped, installing, preparing (getting Java), starting, running, stopping.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

use crate::serverbackup;

pub type Emit = Arc<dyn Fn(&str, Value) + Send + Sync>;

const UA: &str = concat!("Nyx-Launcher/", env!("CARGO_PKG_VERSION"), " (Minecraft launcher, local server hosting)");
const MANIFEST: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const LOG_LINES: usize = 2000;

/// id, label, description, what it runs
pub const SOFTWARE: &[(&str, &str, &str, &str)] = &[
    ("paper", "Paper", "Fast and stable, runs Bukkit/Spigot plugins. The best choice for most servers.", "plugins"),
    ("purpur", "Purpur", "A Paper fork with many extra settings and features.", "plugins"),
    ("folia", "Folia", "A Paper fork for very large servers. Many plugins do not work with it.", "plugins"),
    ("fabric", "Fabric", "A light mod loader. Put Fabric mods into the mods folder.", "mods"),
    ("forge", "Forge", "The classic mod loader. Put Forge mods into the mods folder. Minecraft 1.7.10 and newer.", "mods"),
    ("neoforge", "NeoForge", "The modern successor of Forge. Put NeoForge mods into the mods folder. Minecraft 1.20.1 and newer.", "mods"),
    ("vanilla", "Vanilla", "The official server from Mojang, without plugins or mods.", ""),
];

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Meta {
    pub id: String,
    pub name: String,
    pub software: String,
    pub mc_version: String,
    /// Paper/Purpur/Folia build number or the Fabric/Forge/NeoForge loader version
    #[serde(default)]
    pub build: String,
    #[serde(default = "default_memory")]
    pub memory_mb: u32,
    /// empty = choose automatically
    #[serde(default)]
    pub java_path: String,
    /// extra JVM options, e.g. `-XX:+UseG1GC`
    #[serde(default)]
    pub extra_args: String,
    #[serde(default)]
    pub java_major: u32,
    #[serde(default)]
    pub created: u64,
    #[serde(default)]
    pub last_started: u64,
    #[serde(default)]
    pub backup: BackupCfg,
}

fn default_memory() -> u32 {
    2048
}

/// Backups and restarts of one server (part of server.json).
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct BackupCfg {
    /// Back up the world after the server stopped for a restart and before it starts again.
    #[serde(default = "yes")]
    pub on_restart: bool,
    /// Back up a running server every N hours (0 = off).
    #[serde(default)]
    pub interval_hours: u32,
    /// How many automatic backups are kept.
    #[serde(default = "default_keep")]
    pub keep: u32,
    /// Restart every day at this local time, `HH:MM` (empty = off).
    #[serde(default)]
    pub restart_at: String,
    /// Tell the players a minute before a scheduled restart.
    #[serde(default = "yes")]
    pub restart_warn: bool,
}

fn yes() -> bool {
    true
}

fn default_keep() -> u32 {
    5
}

impl Default for BackupCfg {
    fn default() -> Self {
        BackupCfg { on_restart: true, interval_hours: 0, keep: default_keep(), restart_at: String::new(), restart_warn: true }
    }
}

/// `HH:MM` as minutes since midnight.
fn parse_hhmm(t: &str) -> Option<u32> {
    let (h, m) = t.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// A plugin or mod that was installed from Modrinth (kept in `content.json` next to `server.json`).
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Content {
    pub project_id: String,
    #[serde(default)]
    pub slug: String,
    pub title: String,
    #[serde(default)]
    pub icon_url: String,
    pub version_id: String,
    #[serde(default)]
    pub version_number: String,
    pub file: String,
    /// installed only because another project needs it
    #[serde(default)]
    pub dependency: bool,
}

/// Modrinth loaders and the folder for each server software. Vanilla has none.
fn content_info(software: &str) -> Option<(&'static [&'static str], &'static str)> {
    match software {
        "paper" => Some((&["paper", "spigot", "bukkit"], "plugins")),
        "purpur" => Some((&["purpur", "paper", "spigot", "bukkit"], "plugins")),
        "folia" => Some((&["folia"], "plugins")),
        "fabric" => Some((&["fabric"], "mods")),
        "forge" => Some((&["forge"], "mods")),
        "neoforge" => Some((&["neoforge"], "mods")),
        _ => None,
    }
}

/// Forge and NeoForge are installed by running their installer (no single server jar).
fn needs_installer(software: &str) -> bool {
    matches!(software, "forge" | "neoforge")
}

/// The second part of a Minecraft version: `1.20.1` -> 20.
fn mc_minor(mc: &str) -> u32 {
    mc.split('.').nth(1).and_then(|p| p.parse().ok()).unwrap_or(0)
}

fn mc_major(mc: &str) -> u32 {
    mc.split('.').next().and_then(|p| p.parse().ok()).unwrap_or(0)
}

/// Minecraft versions that have a Forge / NeoForge server.
/// Forge: 1.7.10 and newer (including 26.x). NeoForge: 1.20.1 (old numbering), 1.20.2 and newer.
fn installer_mc_ok(software: &str, mc: &str) -> bool {
    if !is_release(mc) {
        return false;
    }
    if mc_major(mc) >= 26 {
        return true;
    }
    if software == "neoforge" {
        mc == "1.20.1" || cmp_versions(mc, "1.20.2") != std::cmp::Ordering::Less
    } else {
        cmp_versions(mc, "1.7.10") != std::cmp::Ordering::Less
    }
}

/// Newer servers start with an arguments file made by the installer. Forge before 1.17 starts with `-jar forge-....jar`.
fn uses_args_file(software: &str, mc: &str) -> bool {
    software != "forge" || mc_major(mc) >= 26 || mc_minor(mc) >= 17
}

/// The jar that starts an old Forge server (the installer names it differently from version to version).
fn forge_launch_jar(data: &Path, build: &str) -> Option<String> {
    let mut names: Vec<String> = std::fs::read_dir(data)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("forge-") && n.ends_with(".jar") && !n.contains("installer") && !n.contains("shim"))
        .collect();
    if names.iter().any(|n| n.contains(build)) {
        names.retain(|n| n.contains(build));
    }
    names.sort_by_key(|n| (n.contains("universal"), n.len()));
    names.into_iter().next()
}

/// The Minecraft version a NeoForge version belongs to.
/// Old numbering (3 parts): `21.1.172` -> `1.21.1`, `21.0.5` -> `1.21`.
/// New numbering (4 parts, from 26.1): `26.1.2.76` -> `26.1.2`, `26.1.0.10-beta` -> `26.1`.
/// Betas count too, alphas and snapshots do not. Anything else gives `None`.
fn neoforge_mc(v: &str) -> Option<String> {
    if v.contains("alpha") || v.contains("snapshot") {
        return None;
    }
    let core = v.split('-').next()?;
    let parts: Vec<u32> = core.split('.').map(|p| p.parse().ok()).collect::<Option<Vec<u32>>>()?;
    let a = *parts.first()?;
    if (20..26).contains(&a) && parts.len() == 3 {
        let b = parts[1];
        Some(if b == 0 { format!("1.{a}") } else { format!("1.{a}.{b}") })
    } else if a >= 26 && parts.len() >= 4 {
        let (b, c) = (parts[1], parts[2]);
        Some(if c == 0 { format!("{a}.{b}") } else { format!("{a}.{b}.{c}") })
    } else {
        None
    }
}

/// The file with the launch arguments that the Forge/NeoForge installer creates, relative to the server's data folder.
fn args_file(software: &str, mc: &str, build: &str) -> String {
    let plat = if cfg!(windows) { "win" } else { "unix" };
    if software == "neoforge" && mc == "1.20.1" {
        format!("libraries/net/neoforged/forge/{mc}-{build}/{plat}_args.txt")
    } else if software == "neoforge" {
        format!("libraries/net/neoforged/neoforge/{build}/{plat}_args.txt")
    } else {
        format!("libraries/net/minecraftforge/forge/{mc}-{build}/{plat}_args.txt")
    }
}

/// All `<version>` entries of a Maven metadata file.
fn maven_versions(xml: &str) -> Vec<String> {
    xml.split("<version>").skip(1).filter_map(|p| p.split("</version>").next()).map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).collect()
}

/// Where the files of a Modrinth modpack may be downloaded from (the .mrpack format allows only these).
const PACK_HOSTS: &[&str] = &["https://cdn.modrinth.com/", "https://github.com/", "https://raw.githubusercontent.com/", "https://gitlab.com/"];

const NEOFORGE_OLD_META: &str = "https://maven.neoforged.net/releases/net/neoforged/forge/maven-metadata.xml";
const FORGE_META: &str = "https://maven.minecraftforge.net/net/minecraftforge/forge/maven-metadata.xml";
const NEOFORGE_META: &str = "https://maven.neoforged.net/releases/net/neoforged/neoforge/maven-metadata.xml";
const FORGE_PROMOS: &str = "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json";

fn urlenc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

fn valid_project_id(p: &str) -> bool {
    !p.is_empty() && p.len() <= 64 && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A plain jar file name, never a path.
fn valid_jar_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 150
        && n.to_lowercase().ends_with(".jar")
        && Path::new(n).file_name().map(|f| f == std::ffi::OsStr::new(n)).unwrap_or(false)
        && !n.chars().any(|c| matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control())
}

enum Cmd {
    Line(String),
    Kill,
}

struct Run {
    tx: mpsc::UnboundedSender<Cmd>,
}

#[derive(Default)]
struct Inner {
    /// every server that is not stopped
    state: HashMap<String, String>,
    run: HashMap<String, Run>,
    players: HashMap<String, Vec<String>>,
    logs: HashMap<String, VecDeque<String>>,
    /// how often "Saved the game" appeared in the console (a backup waits for the next one)
    saves: HashMap<String, u64>,
    /// servers with a backup, restore or restart in progress
    busy: HashSet<String>,
    /// the day (local) of the last scheduled restart, so it runs once
    restart_day: HashMap<String, i64>,
    /// when the last automatic backup was tried (a failed one is not retried every 30 seconds)
    last_try: HashMap<String, u64>,
}

pub struct Servers {
    root: PathBuf,
    client: reqwest::Client,
    emit: Emit,
    inner: Mutex<Inner>,
    content_lock: tokio::sync::Mutex<()>,
    /// minutes east of UTC, set by the window (schedules use the local time)
    tz_minutes: AtomicI32,
}

// ---------------------------------------------------------------------------------------------
// small helpers
// ---------------------------------------------------------------------------------------------

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Copies a folder with everything in it (not the `session.lock` of a world).
fn copy_dir_all(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.file_name() == "session.lock" {
            continue;
        }
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        let to = dst.join(entry.file_name());
        if kind.is_dir() {
            copy_dir_all(&entry.path(), &to)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), &to).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn new_id() -> String {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("s{n:x}")
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric())
}

fn clean_name(name: &str) -> Result<String, String> {
    let n = name.trim();
    if n.is_empty() {
        return Err("Enter a name for the server".into());
    }
    if n.chars().count() > 40 || n.chars().any(|c| c.is_control()) {
        return Err("The name is too long or contains invalid characters".into());
    }
    Ok(n.to_string())
}

fn srvlabel(software: &str) -> &'static str {
    SOFTWARE.iter().find(|x| x.0 == software).map(|x| x.1).unwrap_or("this server")
}

fn net_err(e: reqwest::Error) -> String {
    let msg = format!("{e}");
    if e.is_connect() || e.is_timeout() || msg.contains("dns error") || msg.contains("error sending request") {
        format!("{msg}\nNo internet connection?")
    } else {
        msg
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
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

fn s(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_string()
}

/// `1.21.10` > `1.21.9` > `1.8`; anything that is not made of numbers and dots is not a release.
fn is_release(v: &str) -> bool {
    !v.is_empty() && v.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

fn cmp_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let pa: Vec<u64> = a.split('.').map(|p| p.parse().unwrap_or(0)).collect();
    let pb: Vec<u64> = b.split('.').map(|p| p.parse().unwrap_or(0)).collect();
    pa.cmp(&pb)
}

fn strip_ansi(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                while let Some(&n) = chars.peek() {
                    chars.next();
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// The Java major version Minecraft needs, if the version JSON of Mojang cannot be read.
fn java_for_version(v: &str) -> u32 {
    let parts: Vec<u32> = v.split('.').map(|p| p.parse().unwrap_or(0)).collect();
    let (a, b, c) = (parts.first().copied().unwrap_or(1), parts.get(1).copied().unwrap_or(0), parts.get(2).copied().unwrap_or(0));
    if a >= 26 {
        25
    } else if b >= 21 || (b == 20 && c >= 5) {
        21
    } else if b >= 17 {
        17
    } else {
        8
    }
}

/// Adoptium offers runtimes for these versions.
fn runtime_major(required: u32) -> u32 {
    match required {
        0..=8 => 8,
        9..=17 => 17,
        18..=21 => 21,
        n => n,
    }
}

fn java_acceptable(found: u32, required: u32) -> bool {
    found == required || (required >= 17 && found >= required && found <= required.max(21) + 4)
}

fn java_name() -> &'static str {
    if cfg!(windows) {
        "java.exe"
    } else {
        "java"
    }
}

fn find_java_in(dir: &Path, depth: u32) -> Option<PathBuf> {
    let direct = dir.join("bin").join(java_name());
    if direct.is_file() {
        return Some(direct);
    }
    if depth == 0 {
        return None;
    }
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(j) = find_java_in(&p, depth - 1) {
                return Some(j);
            }
        }
    }
    None
}

/// Runs `java -version` and reads the major version (`1.8.0_392` -> 8, `21.0.2` -> 21).
async fn java_major(path: &Path) -> Option<u32> {
    let mut c = tokio::process::Command::new(path);
    c.arg("-version").stdin(std::process::Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    c.creation_flags(0x0800_0000);
    let out = tokio::time::timeout(Duration::from_secs(15), c.output()).await.ok()?.ok()?;
    let text = String::from_utf8_lossy(&out.stderr).to_string() + &String::from_utf8_lossy(&out.stdout);
    let start = text.find('"')? + 1;
    let ver = &text[start..start + text[start..].find('"')?];
    let mut it = ver.split(|c: char| !c.is_ascii_digit());
    let first: u32 = it.next()?.parse().ok()?;
    if first == 1 {
        it.next()?.parse().ok()
    } else {
        Some(first)
    }
}

fn system_java_candidates() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    if let Some(home) = std::env::var_os("JAVA_HOME") {
        out.push(PathBuf::from(home).join("bin").join(java_name()));
    }
    out.push(PathBuf::from(java_name())); // found through PATH
    let mut roots: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramFiles", "ProgramW6432"] {
            if let Some(pf) = std::env::var_os(var) {
                for vendor in ["Java", "Eclipse Adoptium", "Microsoft", "Zulu", "Amazon Corretto", "BellSoft", "Semeru"] {
                    roots.push(PathBuf::from(&pf).join(vendor));
                }
            }
        }
    } else {
        for r in ["/usr/lib/jvm", "/usr/lib64/jvm", "/usr/java", "/opt/java", "/opt/jdk", "/opt/jdks", "/Library/Java/JavaVirtualMachines"] {
            roots.push(PathBuf::from(r));
        }
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            roots.push(home.join(".sdkman/candidates/java")); // SDKMAN
            roots.push(home.join(".jdks")); // IntelliJ downloads
            roots.push(home.join(".local/share/mise/installs/java"));
            roots.push(home.join(".asdf/installs/java"));
        }
    }
    for r in roots {
        if let Ok(rd) = std::fs::read_dir(&r) {
            for e in rd.flatten() {
                if let Some(j) = find_java_in(&e.path(), 2) {
                    out.push(j);
                }
            }
        }
    }
    let mut seen = HashSet::new();
    out.retain(|p| seen.insert(p.clone()));
    out
}

fn port_free(port: u16) -> bool {
    std::net::TcpListener::bind(("0.0.0.0", port)).is_ok()
}

fn safe_relative(path: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for c in path.components().skip(1) {
        match c {
            Component::Normal(n) => out.push(n),
            Component::CurDir => {}
            _ => return None,
        }
    }
    if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Unpacks a Temurin archive and drops the top folder (`jdk-21.0.2+13-jre/...`).
fn extract_runtime(archive: &Path, dest: &Path) -> Result<(), String> {
    let _ = std::fs::remove_dir_all(dest);
    std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let name = archive.to_string_lossy().to_lowercase();
    if name.ends_with(".zip") {
        let f = std::fs::File::open(archive).map_err(|e| e.to_string())?;
        let mut zip = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
            let Some(inner) = entry.enclosed_name() else { continue };
            let Some(rel) = safe_relative(&inner) else { continue };
            let target = dest.join(rel);
            if entry.is_dir() {
                std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
            } else {
                if let Some(p) = target.parent() {
                    std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
                }
                let mut out = std::fs::File::create(&target).map_err(|e| e.to_string())?;
                std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
            }
        }
    } else {
        let f = std::fs::File::open(archive).map_err(|e| e.to_string())?;
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(f));
        for entry in tar.entries().map_err(|e| e.to_string())? {
            let mut entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path().map_err(|e| e.to_string())?.into_owned();
            let Some(rel) = safe_relative(&path) else { continue };
            let target = dest.join(rel);
            if let Some(p) = target.parent() {
                std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            entry.unpack(&target).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// server.properties
// ---------------------------------------------------------------------------------------------

fn prop_escape(v: &str) -> String {
    let mut out = String::new();
    for c in v.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            c if c.is_ascii() && !c.is_control() => out.push(c),
            c => {
                let mut b = [0u16; 2];
                for u in c.encode_utf16(&mut b) {
                    out.push_str(&format!("\\u{:04x}", u));
                }
            }
        }
    }
    out
}

fn prop_unescape(v: &str) -> String {
    let mut units: Vec<u16> = Vec::new();
    let mut chars = v.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            let mut b = [0u16; 2];
            units.extend_from_slice(c.encode_utf16(&mut b));
            continue;
        }
        match chars.next() {
            Some('u') => {
                let hex: String = (0..4).filter_map(|_| chars.next()).collect();
                if let Ok(u) = u16::from_str_radix(&hex, 16) {
                    units.push(u);
                }
            }
            Some('n') => units.push(b'\n' as u16),
            Some(o) => {
                let mut b = [0u16; 2];
                units.extend_from_slice(o.encode_utf16(&mut b));
            }
            None => {}
        }
    }
    String::from_utf16_lossy(&units)
}

fn prop_line_key(line: &str) -> Option<&str> {
    let t = line.trim_start();
    if t.is_empty() || t.starts_with('#') || t.starts_with('!') {
        return None;
    }
    let end = t.find(['=', ':']).unwrap_or(t.len());
    Some(t[..end].trim())
}

fn prop_get(lines: &[String], key: &str) -> Option<String> {
    lines.iter().rev().find_map(|l| {
        if prop_line_key(l) == Some(key) {
            let t = l.trim_start();
            let idx = t.find(['=', ':'])?;
            Some(prop_unescape(t[idx + 1..].trim_start()))
        } else {
            None
        }
    })
}

fn prop_set(lines: &mut Vec<String>, key: &str, value: &str) {
    let new = format!("{key}={}", prop_escape(value));
    if let Some(l) = lines.iter_mut().find(|l| prop_line_key(l) == Some(key)) {
        *l = new;
    } else {
        lines.push(new);
    }
}

fn valid_prop_key(k: &str) -> bool {
    !k.is_empty() && k.len() <= 60 && k.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.')
}

// ---------------------------------------------------------------------------------------------
// the service
// ---------------------------------------------------------------------------------------------

struct Download {
    url: String,
    sha256: Option<String>,
    sha1: Option<String>,
    build: String,
}

impl Servers {
    pub fn new(root: PathBuf, client: reqwest::Client, emit: Emit) -> Arc<Self> {
        Arc::new(Servers { root, client, emit, inner: Mutex::new(Inner::default()), content_lock: tokio::sync::Mutex::new(()), tz_minutes: AtomicI32::new(0) })
    }

    fn st(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn servers_dir(&self) -> PathBuf {
        self.root.join("servers")
    }

    fn dir(&self, id: &str) -> PathBuf {
        self.servers_dir().join(id)
    }

    pub fn data_dir(&self, id: &str) -> Result<PathBuf, String> {
        if !valid_id(id) {
            return Err("Unknown server".into());
        }
        Ok(self.dir(id).join("data"))
    }

    fn load(&self, id: &str) -> Result<Meta, String> {
        if !valid_id(id) {
            return Err("Unknown server".into());
        }
        let bytes = std::fs::read(self.dir(id).join("server.json")).map_err(|_| "Unknown server".to_string())?;
        serde_json::from_slice(&bytes).map_err(|e| format!("server.json is damaged: {e}"))
    }

    fn save(&self, m: &Meta) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(m).map_err(|e| e.to_string())?;
        write_atomic(&self.dir(&m.id).join("server.json"), &bytes)
    }

    // ----- state and events -----

    fn state_of(&self, id: &str) -> String {
        self.st().state.get(id).cloned().unwrap_or_else(|| "stopped".into())
    }

    fn emit_status(&self, id: &str, extra: Value) {
        let (state, players) = {
            let g = self.st();
            (g.state.get(id).cloned().unwrap_or_else(|| "stopped".into()), g.players.get(id).cloned().unwrap_or_default())
        };
        let mut v = json!({ "id": id, "state": state, "players": players });
        if let (Some(o), Some(e)) = (v.as_object_mut(), extra.as_object()) {
            for (k, val) in e {
                o.insert(k.clone(), val.clone());
            }
        }
        (self.emit)("server-status", v);
    }

    fn begin(&self, id: &str, state: &str) -> Result<(), String> {
        {
            let mut g = self.st();
            if let Some(cur) = g.state.get(id) {
                return Err(format!("This server is busy ({cur})"));
            }
            g.state.insert(id.to_string(), state.to_string());
        }
        self.emit_status(id, json!({}));
        Ok(())
    }

    fn set_state(&self, id: &str, state: &str) {
        self.st().state.insert(id.to_string(), state.to_string());
        self.emit_status(id, json!({}));
    }

    fn clear(&self, id: &str) {
        let mut g = self.st();
        g.state.remove(id);
        g.run.remove(id);
        g.players.remove(id);
    }

    fn log(&self, id: &str, line: &str) {
        {
            let mut g = self.st();
            let buf = g.logs.entry(id.to_string()).or_default();
            buf.push_back(line.to_string());
            while buf.len() > LOG_LINES {
                buf.pop_front();
            }
        }
        (self.emit)("server-log", json!({ "id": id, "line": line }));
    }

    fn progress(&self, id: &str, done: u64, total: u64, label: &str) {
        (self.emit)("server-progress", json!({ "id": id, "done": done, "total": total, "label": label }));
    }

    fn on_line(&self, id: &str, raw: &str) {
        let line = strip_ansi(raw.trim_end_matches(['\r', '\n']));
        if line.trim().is_empty() {
            return;
        }
        self.log(id, &line);
        if line.contains("Saved the game") || line.contains("Saved the world") {
            *self.st().saves.entry(id.to_string()).or_insert(0) += 1;
        }
        if line.contains("Done (") && line.contains("For help, type") && self.state_of(id) == "starting" {
            self.set_state(id, "running");
        }
        // "[12:00:00 INFO]: Steve joined the game" / "... left the game"
        if let Some(pos) = line.find("]: ") {
            let msg = line[pos + 3..].trim();
            let changed = if let Some(name) = msg.strip_suffix(" joined the game") {
                let name = name.trim();
                if !name.is_empty() && !name.contains(' ') && !name.starts_with('<') {
                    let mut g = self.st();
                    let list = g.players.entry(id.to_string()).or_default();
                    if !list.iter().any(|p| p == name) {
                        list.push(name.to_string());
                    }
                    true
                } else {
                    false
                }
            } else if let Some(name) = msg.strip_suffix(" left the game") {
                let name = name.trim();
                let mut g = self.st();
                if let Some(list) = g.players.get_mut(id) {
                    list.retain(|p| p != name);
                }
                true
            } else {
                false
            };
            if changed {
                self.emit_status(id, json!({}));
            }
        }
    }

    // ----- network -----

    async fn get_bytes(&self, url: &str) -> Result<Vec<u8>, String> {
        let r = self.client.get(url).header("User-Agent", UA).send().await.map_err(net_err)?;
        let status = r.status();
        if !status.is_success() {
            let host = url.split('/').nth(2).unwrap_or(url);
            return Err(format!("{host} answered with HTTP {}", status.as_u16()));
        }
        Ok(r.bytes().await.map_err(net_err)?.to_vec())
    }

    async fn get_json(&self, url: &str) -> Result<Value, String> {
        let b = self.get_bytes(url).await?;
        serde_json::from_slice(&b).map_err(|e| format!("Unexpected answer from {url}: {e}"))
    }

    async fn download(
        &self,
        id: &str,
        url: &str,
        dest: &Path,
        label: &str,
        sha256: Option<&str>,
        sha1: Option<&str>,
    ) -> Result<(), String> {
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        let part = dest.with_extension("part");
        let mut resp = self.client.get(url).header("User-Agent", UA).send().await.map_err(net_err)?;
        if !resp.status().is_success() {
            let host = url.split('/').nth(2).unwrap_or(url);
            return Err(format!("{host} answered with HTTP {}", resp.status().as_u16()));
        }
        let total = resp.content_length().unwrap_or(0);
        let mut file = tokio::fs::File::create(&part).await.map_err(|e| e.to_string())?;
        let (mut h256, mut h1) = (Sha256::new(), Sha1::new());
        let mut done = 0u64;
        let mut last = std::time::Instant::now();
        let result: Result<(), String> = async {
            while let Some(chunk) = resp.chunk().await.map_err(net_err)? {
                h256.update(&chunk);
                h1.update(&chunk);
                file.write_all(&chunk).await.map_err(|e| e.to_string())?;
                done += chunk.len() as u64;
                if last.elapsed() >= Duration::from_millis(120) {
                    self.progress(id, done, total, label);
                    last = std::time::Instant::now();
                }
            }
            file.flush().await.map_err(|e| e.to_string())?;
            Ok(())
        }
        .await;
        drop(file);
        if let Err(e) = result {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
        if let Some(want) = sha256 {
            if !hex(&h256.finalize()).eq_ignore_ascii_case(want) {
                let _ = std::fs::remove_file(&part);
                return Err("The downloaded file is damaged (checksum does not match). Try again.".into());
            }
        } else if let Some(want) = sha1 {
            if !hex(&h1.finalize()).eq_ignore_ascii_case(want) {
                let _ = std::fs::remove_file(&part);
                return Err("The downloaded file is damaged (checksum does not match). Try again.".into());
            }
        }
        if dest.exists() {
            let _ = std::fs::remove_file(dest);
        }
        std::fs::rename(&part, dest).map_err(|e| e.to_string())?;
        self.progress(id, done, total.max(done), label);
        Ok(())
    }

    // ----- versions and downloads -----

    pub fn software() -> Value {
        Value::Array(SOFTWARE.iter().map(|(id, label, desc, kind)| json!({ "id": id, "label": label, "description": desc, "kind": kind })).collect())
    }

    pub async fn versions(&self, software: &str) -> Result<Vec<String>, String> {
        match software {
            "vanilla" => {
                let m = self.get_json(MANIFEST).await?;
                Ok(m["versions"]
                    .as_array()
                    .map(|a| a.iter().filter(|v| v["type"] == "release").map(|v| s(v, "id")).collect())
                    .unwrap_or_default())
            }
            "paper" | "folia" => {
                let v = self.get_json(&format!("https://fill.papermc.io/v3/projects/{software}")).await?;
                let mut all: Vec<String> = v["versions"]
                    .as_object()
                    .map(|o| o.values().filter_map(Value::as_array).flatten().filter_map(|x| x.as_str().map(str::to_string)).collect())
                    .unwrap_or_default();
                all.retain(|x| is_release(x));
                all.sort_by(|a, b| cmp_versions(b, a));
                Ok(all)
            }
            "purpur" => {
                let v = self.get_json("https://api.purpurmc.org/v2/purpur").await?;
                let mut all: Vec<String> = v["versions"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
                all.retain(|x| is_release(x));
                all.sort_by(|a, b| cmp_versions(b, a));
                Ok(all)
            }
            "fabric" => {
                let v = self.get_json("https://meta.fabricmc.net/v2/versions/game").await?;
                Ok(v.as_array()
                    .map(|a| a.iter().filter(|g| g["stable"] == true).map(|g| s(g, "version")).filter(|x| is_release(x)).collect())
                    .unwrap_or_default())
            }
            "neoforge" => {
                let xml = String::from_utf8_lossy(&self.get_bytes(NEOFORGE_META).await?).into_owned();
                let mut all: Vec<String> = maven_versions(&xml).iter().filter_map(|v| neoforge_mc(v)).collect();
                // NeoForge for 1.20.1 is published under the old name "forge"
                if let Ok(b) = self.get_bytes(NEOFORGE_OLD_META).await {
                    let old = String::from_utf8_lossy(&b).into_owned();
                    all.extend(maven_versions(&old).iter().filter_map(|v| v.split('-').next().map(str::to_string)).filter(|m| installer_mc_ok("neoforge", m)));
                }
                all.sort_by(|a, b| cmp_versions(b, a));
                all.dedup();
                Ok(all)
            }
            "forge" => {
                let v = self.get_json(FORGE_PROMOS).await?;
                let mut all: Vec<String> = v["promos"]
                    .as_object()
                    .map(|o| o.keys().filter_map(|k| k.strip_suffix("-latest").or_else(|| k.strip_suffix("-recommended"))).map(str::to_string).collect())
                    .unwrap_or_default();
                all.retain(|x| installer_mc_ok("forge", x));
                all.sort_by(|a, b| cmp_versions(b, a));
                all.dedup();
                Ok(all)
            }
            _ => Err("Unknown server software".into()),
        }
    }

    /// The Java version this Minecraft version needs (from the version file of Mojang, with a fallback).
    async fn required_java(&self, mc: &str) -> u32 {
        let from_mojang = async {
            let m = self.get_json(MANIFEST).await.ok()?;
            let url = m["versions"].as_array()?.iter().find(|v| v["id"] == mc).map(|v| s(v, "url"))?;
            let j = self.get_json(&url).await.ok()?;
            j["javaVersion"]["majorVersion"].as_u64().map(|n| n as u32)
        };
        from_mojang.await.unwrap_or_else(|| java_for_version(mc))
    }

    async fn resolve(&self, software: &str, mc: &str, hint: Option<&str>) -> Result<Download, String> {
        if let Some(h) = hint {
            if h.is_empty() || !h.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+')) {
                return Err("The loader version of the modpack is not valid".into());
            }
        }
        match software {
            "vanilla" => {
                let m = self.get_json(MANIFEST).await?;
                let url = m["versions"]
                    .as_array()
                    .and_then(|a| a.iter().find(|v| v["id"] == mc))
                    .map(|v| s(v, "url"))
                    .ok_or_else(|| format!("Minecraft {mc} does not exist"))?;
                let j = self.get_json(&url).await?;
                let srv = &j["downloads"]["server"];
                if srv["url"].as_str().is_none() {
                    return Err(format!("Mojang has no server download for {mc}"));
                }
                Ok(Download { url: s(srv, "url"), sha256: None, sha1: Some(s(srv, "sha1")).filter(|x| !x.is_empty()), build: String::new() })
            }
            "paper" | "folia" => {
                let builds = self.get_json(&format!("https://fill.papermc.io/v3/projects/{software}/versions/{mc}/builds")).await?;
                let arr = builds.as_array().ok_or_else(|| format!("{software} has no builds for {mc}"))?;
                let best = arr
                    .iter()
                    .filter(|b| b["channel"] == "STABLE")
                    .max_by_key(|b| b["id"].as_u64().unwrap_or(0))
                    .ok_or_else(|| format!("There is no stable {software} build for Minecraft {mc} yet. Pick another version."))?;
                let d = &best["downloads"]["server:default"];
                if d["url"].as_str().is_none() {
                    return Err(format!("{software} has no download for {mc}"));
                }
                Ok(Download {
                    url: s(d, "url"),
                    sha256: Some(s(&d["checksums"], "sha256")).filter(|x| !x.is_empty()),
                    sha1: None,
                    build: best["id"].as_u64().map(|n| n.to_string()).unwrap_or_default(),
                })
            }
            "purpur" => {
                let v = self.get_json(&format!("https://api.purpurmc.org/v2/purpur/{mc}")).await?;
                let latest = s(&v["builds"], "latest");
                if latest.is_empty() {
                    return Err(format!("Purpur has no build for Minecraft {mc}"));
                }
                Ok(Download { url: format!("https://api.purpurmc.org/v2/purpur/{mc}/{latest}/download"), sha256: None, sha1: None, build: latest })
            }
            "fabric" => {
                let loaders = self.get_json("https://meta.fabricmc.net/v2/versions/loader").await?;
                let installers = self.get_json("https://meta.fabricmc.net/v2/versions/installer").await?;
                let pick = |v: &Value| -> Option<String> {
                    let a = v.as_array()?;
                    a.iter().find(|x| x["stable"] == true).or_else(|| a.first()).map(|x| s(x, "version"))
                };
                let loader = match hint {
                    Some(h) => h.to_string(),
                    None => pick(&loaders).ok_or("Could not find a Fabric loader version")?,
                };
                let installer = pick(&installers).ok_or("Could not find a Fabric installer version")?;
                Ok(Download {
                    url: format!("https://meta.fabricmc.net/v2/versions/loader/{mc}/{loader}/{installer}/server/jar"),
                    sha256: None,
                    sha1: None,
                    build: loader,
                })
            }
            "neoforge" if mc == "1.20.1" => {
                let v = match hint {
                    Some(h) => h.to_string(),
                    None => {
                        let xml = String::from_utf8_lossy(&self.get_bytes(NEOFORGE_OLD_META).await?).into_owned();
                        let prefix = format!("{mc}-");
                        let mut found: Vec<String> = maven_versions(&xml).into_iter().filter_map(|v| v.strip_prefix(&prefix).map(str::to_string)).collect();
                        found.sort_by(|a, b| cmp_versions(a, b));
                        found.pop().ok_or("NeoForge has no build for Minecraft 1.20.1. Pick another version.")?
                    }
                };
                Ok(Download {
                    url: format!("https://maven.neoforged.net/releases/net/neoforged/forge/{mc}-{v}/forge-{mc}-{v}-installer.jar"),
                    sha256: None,
                    sha1: None,
                    build: v,
                })
            }
            "neoforge" => {
                if let Some(v) = hint {
                    return Ok(Download {
                        url: format!("https://maven.neoforged.net/releases/net/neoforged/neoforge/{v}/neoforge-{v}-installer.jar"),
                        sha256: None,
                        sha1: None,
                        build: v.to_string(),
                    });
                }
                let xml = String::from_utf8_lossy(&self.get_bytes(NEOFORGE_META).await?).into_owned();
                let mut found: Vec<String> = maven_versions(&xml).into_iter().filter(|v| neoforge_mc(v).as_deref() == Some(mc)).collect();
                let core = |v: &str| v.split('-').next().unwrap_or(v).to_string();
                found.sort_by(|a, b| cmp_versions(&core(a.as_str()), &core(b.as_str())));
                // a stable build if there is one, otherwise the newest beta
                let pick = found.iter().rev().find(|v| !v.contains('-')).or_else(|| found.last()).cloned();
                let v = pick.ok_or_else(|| format!("NeoForge has no build for Minecraft {mc}. Pick another version."))?;
                Ok(Download {
                    url: format!("https://maven.neoforged.net/releases/net/neoforged/neoforge/{v}/neoforge-{v}-installer.jar"),
                    sha256: None,
                    sha1: None,
                    build: v,
                })
            }
            "forge" => {
                let v = match hint {
                    Some(h) => h.to_string(),
                    None => {
                        let promos = self.get_json(FORGE_PROMOS).await?;
                        ["recommended", "latest"]
                            .iter()
                            .find_map(|k| promos["promos"][format!("{mc}-{k}")].as_str().map(str::to_string))
                            .ok_or_else(|| format!("Forge has no build for Minecraft {mc}. Pick another version."))?
                    }
                };
                // old builds are sometimes published as `1.7.10-10.13.4.1614-1.7.10`, ask the Maven index for the real name
                let mut full = format!("{mc}-{v}");
                if !uses_args_file("forge", mc) {
                    if let Ok(b) = self.get_bytes(FORGE_META).await {
                        let xml = String::from_utf8_lossy(&b).into_owned();
                        let all = maven_versions(&xml);
                        let dashed = format!("{full}-");
                        if let Some(f) = all.iter().find(|x| **x == full).or_else(|| all.iter().find(|x| x.starts_with(&dashed))) {
                            full = f.clone();
                        }
                    }
                }
                Ok(Download {
                    url: format!("https://maven.minecraftforge.net/net/minecraftforge/forge/{full}/forge-{full}-installer.jar"),
                    sha256: None,
                    sha1: None,
                    build: v,
                })
            }
            _ => Err("Unknown server software".into()),
        }
    }

    // ----- java -----

    async fn ensure_java(&self, id: &str, meta: &Meta) -> Result<PathBuf, String> {
        let required = if meta.java_major > 0 { meta.java_major } else { self.required_java(&meta.mc_version).await };
        if !meta.java_path.trim().is_empty() {
            let p = PathBuf::from(meta.java_path.trim());
            return match java_major(&p).await {
                Some(m) if m >= required => Ok(p),
                Some(m) => Err(format!("The Java you chose is version {m}, but Minecraft {} needs Java {required} or newer", meta.mc_version)),
                None => Err("The Java you chose does not work. Clear the Java field to let Nyx pick one.".into()),
            };
        }
        let want = runtime_major(required);
        // 1. a runtime Nyx installed earlier
        let managed = self.root.join("runtimes").join(format!("java-{want}"));
        if let Some(j) = find_java_in(&managed, 3) {
            if java_major(&j).await.is_some() {
                return Ok(j);
            }
        }
        // 2. Java that is already on this PC
        for cand in system_java_candidates() {
            if let Some(m) = java_major(&cand).await {
                if java_acceptable(m, required) {
                    return Ok(cand);
                }
            }
        }
        // 3. download Temurin
        self.install_runtime(id, want).await?;
        find_java_in(&managed, 3).ok_or_else(|| "The downloaded Java could not be found".to_string())
    }

    async fn install_runtime(&self, id: &str, major: u32) -> Result<(), String> {
        let os = if cfg!(windows) {
            "windows"
        } else if cfg!(target_os = "macos") {
            "mac"
        } else {
            "linux"
        };
        let arch = match std::env::consts::ARCH {
            "x86_64" => "x64",
            "aarch64" => "aarch64",
            other => return Err(format!("Nyx cannot download Java for {other}. Install Java {major} and set it in the server settings.")),
        };
        let url = format!("https://api.adoptium.net/v3/binary/latest/{major}/ga/{os}/{arch}/jre/hotspot/normal/eclipse");
        let runtimes = self.root.join("runtimes");
        let archive = runtimes.join(if cfg!(windows) { format!("java-{major}.zip") } else { format!("java-{major}.tar.gz") });
        let label = format!("Java {major}");
        self.log(id, &format!("[Nyx] Downloading Java {major} (Eclipse Temurin)..."));
        self.download(id, &url, &archive, &label, None, None).await?;
        self.log(id, "[Nyx] Unpacking Java...");
        let dest = runtimes.join(format!("java-{major}"));
        let partial = runtimes.join(format!("java-{major}.partial"));
        let (a, p) = (archive.clone(), partial.clone());
        tokio::task::spawn_blocking(move || extract_runtime(&a, &p)).await.map_err(|e| e.to_string())??;
        let _ = std::fs::remove_dir_all(&dest);
        std::fs::rename(&partial, &dest).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&archive);
        Ok(())
    }

    // ----- list / get -----

    fn props_lines(&self, id: &str) -> Vec<String> {
        let p = self.dir(id).join("data").join("server.properties");
        std::fs::read_to_string(p).map(|t| t.lines().map(str::to_string).collect()).unwrap_or_default()
    }

    fn eula_ok(&self, id: &str) -> bool {
        std::fs::read_to_string(self.dir(id).join("data").join("eula.txt"))
            .map(|t| t.lines().any(|l| l.trim().eq_ignore_ascii_case("eula=true")))
            .unwrap_or(false)
    }

    fn view(&self, m: &Meta) -> Value {
        let lines = self.props_lines(&m.id);
        let port: u16 = prop_get(&lines, "server-port").and_then(|p| p.trim().parse().ok()).unwrap_or(25565);
        let (state, players) = {
            let g = self.st();
            (g.state.get(&m.id).cloned().unwrap_or_else(|| "stopped".into()), g.players.get(&m.id).cloned().unwrap_or_default())
        };
        json!({
            "id": m.id, "name": m.name, "software": m.software, "mcVersion": m.mc_version, "build": m.build,
            "memoryMb": m.memory_mb, "javaPath": m.java_path, "extraArgs": m.extra_args, "javaMajor": m.java_major,
            "created": m.created, "lastStarted": m.last_started, "port": port,
            "eula": self.eula_ok(&m.id), "state": state, "players": players,
            "backup": {
                "onRestart": m.backup.on_restart, "intervalHours": m.backup.interval_hours, "keep": m.backup.keep,
                "restartAt": m.backup.restart_at, "restartWarn": m.backup.restart_warn,
            },
        })
    }

    pub fn list(&self) -> Vec<Value> {
        let mut metas: Vec<Meta> = Vec::new();
        if let Ok(rd) = std::fs::read_dir(self.servers_dir()) {
            for e in rd.flatten() {
                if let Some(id) = e.file_name().to_str() {
                    if let Ok(m) = self.load(id) {
                        metas.push(m);
                    }
                }
            }
        }
        metas.sort_by_key(|m| m.created);
        metas.iter().map(|m| self.view(m)).collect()
    }

    pub fn get(&self, id: &str) -> Result<Value, String> {
        Ok(self.view(&self.load(id)?))
    }

    pub fn console(&self, id: &str) -> Vec<String> {
        self.st().logs.get(id).map(|b| b.iter().cloned().collect()).unwrap_or_default()
    }

    /// The server settings the page shows (key -> value). Missing keys are not listed.
    pub fn get_properties(&self, id: &str) -> Result<Value, String> {
        self.load(id)?;
        let lines = self.props_lines(id);
        let mut map = serde_json::Map::new();
        for l in &lines {
            if let Some(k) = prop_line_key(l) {
                if let Some(v) = prop_get(&lines, k) {
                    map.insert(k.to_string(), Value::String(v));
                }
            }
        }
        Ok(Value::Object(map))
    }

    pub fn set_properties(&self, id: &str, values: Vec<(String, String)>) -> Result<(), String> {
        self.load(id)?;
        let mut lines = self.props_lines(id);
        for (k, v) in values {
            if !valid_prop_key(&k) {
                return Err(format!("Invalid setting name: {k}"));
            }
            if v.contains('\n') || v.contains('\r') || v.len() > 500 {
                return Err(format!("Invalid value for {k}"));
            }
            if k == "server-port" {
                let p: u32 = v.trim().parse().map_err(|_| "The port must be a number".to_string())?;
                if !(1024..=65535).contains(&p) {
                    return Err("The port must be between 1024 and 65535".into());
                }
            }
            prop_set(&mut lines, &k, v.trim_end());
        }
        let mut text = lines.join("\n");
        text.push('\n');
        write_atomic(&self.dir(id).join("data").join("server.properties"), text.as_bytes())
    }

    // ----- create / update / delete -----

    fn free_port(&self) -> u16 {
        let used: HashSet<u16> = self
            .list()
            .iter()
            .filter_map(|v| v["port"].as_u64().map(|p| p as u16))
            .collect();
        (25565u16..25665).find(|p| !used.contains(p) && port_free(*p)).unwrap_or(25565)
    }

    fn check_args(args: &str) -> Result<(), String> {
        for t in args.split_whitespace() {
            if !t.starts_with('-') || t == "-jar" {
                return Err(format!("\"{t}\" is not a valid Java option (they start with -)"));
            }
        }
        Ok(())
    }

    /// Downloads the server software into the server folder. A jar that is already there is kept as `server.jar.bak`.
    async fn install_jar(&self, meta: &mut Meta, hint: Option<&str>) -> Result<(), String> {
        if needs_installer(&meta.software) {
            return self.install_with_installer(meta, hint).await;
        }
        let dl = self.resolve(&meta.software, &meta.mc_version, hint).await?;
        let data = self.dir(&meta.id).join("data");
        std::fs::create_dir_all(&data).map_err(|e| e.to_string())?;
        let jar = data.join("server.jar");
        let incoming = data.join("server.new");
        let label = SOFTWARE.iter().find(|x| x.0 == meta.software).map(|x| x.1).unwrap_or("Server");
        self.download(&meta.id, &dl.url, &incoming, &format!("{label} {}", meta.mc_version), dl.sha256.as_deref(), dl.sha1.as_deref()).await?;
        if jar.exists() {
            let _ = std::fs::remove_file(data.join("server.jar.bak"));
            let _ = std::fs::rename(&jar, data.join("server.jar.bak"));
        }
        std::fs::rename(&incoming, &jar).map_err(|e| e.to_string())?;
        meta.build = dl.build;
        meta.java_major = self.required_java(&meta.mc_version).await;
        Ok(())
    }

    /// Forge and NeoForge: downloads the installer and runs it in the server folder (`--installServer`).
    async fn install_with_installer(&self, meta: &mut Meta, hint: Option<&str>) -> Result<(), String> {
        if !installer_mc_ok(&meta.software, &meta.mc_version) {
            return Err(if meta.software == "neoforge" {
                "NeoForge servers need Minecraft 1.20.1 or newer".into()
            } else {
                "Forge servers need Minecraft 1.7.10 or newer".to_string()
            });
        }
        let label = SOFTWARE.iter().find(|x| x.0 == meta.software).map(|x| x.1).unwrap_or("Server");
        let dl = self.resolve(&meta.software, &meta.mc_version, hint).await?;
        let data = self.dir(&meta.id).join("data");
        std::fs::create_dir_all(&data).map_err(|e| e.to_string())?;
        let installer = data.join("installer.jar");
        // jars of an earlier Forge version must not be mixed up with the new one
        if let Ok(rd) = std::fs::read_dir(&data) {
            for e in rd.filter_map(|e| e.ok()) {
                let n = e.file_name().to_string_lossy().into_owned();
                if n.starts_with("forge-") && n.ends_with(".jar") {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        self.download(&meta.id, &dl.url, &installer, &format!("{label} installer {}", dl.build), dl.sha256.as_deref(), dl.sha1.as_deref()).await?;
        let required = self.required_java(&meta.mc_version).await;
        let mut for_java = meta.clone();
        for_java.java_major = required;
        let java = self.ensure_java(&meta.id, &for_java).await?;
        self.log(&meta.id, &format!("[Nyx] Running the {label} installer. This can take a few minutes..."));
        let mut cmd = tokio::process::Command::new(&java);
        cmd.current_dir(&data)
            .arg("-jar")
            .arg("installer.jar")
            .arg("--installServer")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);
        let child = cmd.spawn().map_err(|e| format!("Could not start Java: {e}"))?;
        let output = child.wait_with_output().await.map_err(|e| format!("The {label} installer could not run: {e}"))?;
        let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&output.stderr));
        let lines: Vec<&str> = text.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
        for l in lines.iter().skip(lines.len().saturating_sub(40)) {
            self.log(&meta.id, &strip_ansi(l));
        }
        let _ = std::fs::remove_file(&installer);
        let _ = std::fs::remove_file(data.join("installer.jar.log"));
        if !output.status.success() {
            return Err(format!("The {label} installer failed (exit code {}). See the console for details.", output.status.code().map_or("?".to_string(), |c| c.to_string())));
        }
        let launch_ok = if uses_args_file(&meta.software, &meta.mc_version) {
            data.join(args_file(&meta.software, &meta.mc_version, &dl.build)).is_file()
        } else {
            forge_launch_jar(&data, &dl.build).is_some()
        };
        if !launch_ok {
            return Err(format!("The {label} installer finished, but the launch files are missing. Try another version."));
        }
        meta.build = dl.build;
        meta.java_major = required;
        Ok(())
    }

    pub async fn create(self: &Arc<Self>, name: &str, software: &str, mc_version: &str, memory_mb: u32) -> Result<Value, String> {
        let name = clean_name(name)?;
        if !SOFTWARE.iter().any(|x| x.0 == software) {
            return Err("Unknown server software".into());
        }
        if !is_release(mc_version) {
            return Err("Choose a Minecraft version".into());
        }
        if !(512..=65536).contains(&memory_mb) {
            return Err("The memory must be between 512 MB and 64 GB".into());
        }
        let id = new_id();
        let mut meta = Meta {
            id: id.clone(),
            name,
            software: software.to_string(),
            mc_version: mc_version.to_string(),
            build: String::new(),
            memory_mb,
            java_path: String::new(),
            extra_args: String::new(),
            java_major: 0,
            created: now(),
            last_started: 0,
            backup: BackupCfg::default(),
        };
        self.begin(&id, "installing")?;
        let result = async {
            std::fs::create_dir_all(self.dir(&id).join("data")).map_err(|e| e.to_string())?;
            self.install_jar(&mut meta, None).await?;
            self.save(&meta)?;
            let port = self.free_port();
            let motd = format!("{} - hosted with Nyx", meta.name);
            self.set_properties(&id, vec![("server-port".into(), port.to_string()), ("motd".into(), motd)])?;
            Ok::<(), String>(())
        }
        .await;
        self.clear(&id);
        match result {
            Ok(()) => {
                self.emit_status(&id, json!({}));
                self.get(&id)
            }
            Err(e) => {
                let _ = std::fs::remove_dir_all(self.dir(&id));
                Err(e)
            }
        }
    }

    // ----- modpack servers (Modrinth .mrpack) -----

    /// Modrinth modpacks that can run on a server (Fabric, Forge or NeoForge).
    pub async fn modpack_search(&self, query: &str, offset: u32) -> Result<Value, String> {
        let facets = json!([
            ["project_type:modpack"],
            ["categories:fabric", "categories:forge", "categories:neoforge"],
            ["server_side:required", "server_side:optional", "server_side:unknown"]
        ]);
        let q = query.trim();
        let url = format!(
            "https://api.modrinth.com/v2/search?query={}&facets={}&limit=20&offset={}&index={}",
            urlenc(q),
            urlenc(&facets.to_string()),
            offset.min(9900),
            if q.is_empty() { "downloads" } else { "relevance" },
        );
        let v = self.get_json(&url).await?;
        let hits: Vec<Value> = v["hits"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|h| {
                        json!({
                            "project_id": s(h, "project_id"), "slug": s(h, "slug"), "title": s(h, "title"),
                            "description": s(h, "description"), "icon_url": h["icon_url"].as_str(), "downloads": h["downloads"].as_u64().unwrap_or(0),
                            "author": s(h, "author"),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(json!({ "hits": hits, "total_hits": v["total_hits"].as_u64().unwrap_or(0) }))
    }

    /// Creates a server from the newest version of a Modrinth modpack: loader, server-side mods and config files.
    pub async fn create_from_modpack(self: &Arc<Self>, name: &str, project_id: &str, memory_mb: u32) -> Result<Value, String> {
        let name = clean_name(name)?;
        if !valid_project_id(project_id) {
            return Err("Unknown modpack".into());
        }
        if !(512..=65536).contains(&memory_mb) {
            return Err("The memory must be between 512 MB and 64 GB".into());
        }
        let loaders = urlenc(&json!(["fabric", "forge", "neoforge"]).to_string());
        let versions = self.get_json(&format!("https://api.modrinth.com/v2/project/{}/version?loaders={loaders}", urlenc(project_id))).await?;
        let arr = versions.as_array().cloned().unwrap_or_default();
        let ver = arr
            .iter()
            .find(|x| x["version_type"] == "release")
            .or_else(|| arr.first())
            .cloned()
            .ok_or("This modpack has no version for Fabric, Forge or NeoForge")?;
        let files = ver["files"].as_array().cloned().unwrap_or_default();
        let file = files.iter().find(|f| f["primary"] == true).or_else(|| files.first()).ok_or("The modpack version has no file")?;
        let url = s(file, "url");
        if !s(file, "filename").ends_with(".mrpack") {
            return Err("This modpack is not in the Modrinth format (.mrpack)".into());
        }
        if !url.starts_with("https://cdn.modrinth.com/") {
            return Err("The download address is not from Modrinth".into());
        }
        let sha1 = s(&file["hashes"], "sha1");
        let id = new_id();
        self.begin(&id, "installing")?;
        let result = self.build_from_pack(&id, &name, &url, &sha1, memory_mb).await;
        self.clear(&id);
        match result {
            Ok(()) => {
                self.emit_status(&id, json!({}));
                self.get(&id)
            }
            Err(e) => {
                let _ = std::fs::remove_dir_all(self.dir(&id));
                Err(e)
            }
        }
    }

    async fn build_from_pack(self: &Arc<Self>, id: &str, name: &str, url: &str, sha1: &str, memory_mb: u32) -> Result<(), String> {
        let data = self.dir(id).join("data");
        std::fs::create_dir_all(&data).map_err(|e| e.to_string())?;
        let pack = self.dir(id).join("pack.mrpack");
        self.download(id, url, &pack, "Modpack", None, Some(sha1).filter(|h| !h.is_empty())).await?;

        let pack_path = pack.clone();
        let index: Value = tokio::task::spawn_blocking(move || -> Result<Value, String> {
            let f = std::fs::File::open(&pack_path).map_err(|e| e.to_string())?;
            let mut z = zip::ZipArchive::new(f).map_err(|e| format!("The modpack file is damaged: {e}"))?;
            let mut entry = z.by_name("modrinth.index.json").map_err(|_| "The modpack has no modrinth.index.json".to_string())?;
            let mut buf = Vec::new();
            std::io::Read::read_to_end(&mut entry, &mut buf).map_err(|e| e.to_string())?;
            serde_json::from_slice(&buf).map_err(|e| format!("The modpack index is not valid: {e}"))
        })
        .await
        .map_err(|e| e.to_string())??;

        let deps = &index["dependencies"];
        let mc = s(deps, "minecraft");
        if !is_release(&mc) {
            return Err("The modpack does not name a Minecraft release version".into());
        }
        let (software, hint) = if let Some(v) = deps["fabric-loader"].as_str() {
            ("fabric", v.to_string())
        } else if let Some(v) = deps["neoforge"].as_str() {
            ("neoforge", v.to_string())
        } else if let Some(v) = deps["forge"].as_str() {
            ("forge", v.to_string())
        } else if deps["quilt-loader"].is_string() {
            return Err("Quilt modpacks do not work on Nyx servers. Pick a Fabric, Forge or NeoForge modpack.".into());
        } else {
            return Err("This modpack has no mod loader".into());
        };

        let mut meta = Meta {
            id: id.to_string(),
            name: name.to_string(),
            software: software.to_string(),
            mc_version: mc,
            build: String::new(),
            memory_mb,
            java_path: String::new(),
            extra_args: String::new(),
            java_major: 0,
            created: now(),
            last_started: 0,
            backup: BackupCfg::default(),
        };
        self.install_jar(&mut meta, Some(hint.as_str())).await?;
        self.save(&meta)?;

        // the mods and other files that are meant for servers
        struct Job {
            path: PathBuf,
            url: String,
            sha1: String,
            name: String,
        }
        let mut jobs: Vec<Job> = Vec::new();
        for f in index["files"].as_array().cloned().unwrap_or_default() {
            if f["env"]["server"].as_str() == Some("unsupported") {
                continue;
            }
            let rel = s(&f, "path");
            if rel.starts_with('/') || rel.starts_with('\\') {
                return Err(format!("The modpack contains an unsafe file path: {rel}"));
            }
            let path = safe_relative(&Path::new("x").join(&rel)).ok_or_else(|| format!("The modpack contains an unsafe file path: {rel}"))?;
            let url = f["downloads"][0].as_str().unwrap_or_default().to_string();
            if !PACK_HOSTS.iter().any(|h| url.starts_with(h)) {
                return Err(format!("A file of the modpack comes from an unknown source: {rel}"));
            }
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| rel.clone());
            jobs.push(Job { path, url, sha1: s(&f["hashes"], "sha1"), name });
        }
        let total = jobs.len() as u64;
        let sem = Arc::new(tokio::sync::Semaphore::new(6));
        let done = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let mut set = tokio::task::JoinSet::new();
        for j in jobs {
            let (this, sem, done, data, id) = (self.clone(), sem.clone(), done.clone(), data.clone(), id.to_string());
            set.spawn(async move {
                let _permit = sem.acquire_owned().await.map_err(|e| e.to_string())?;
                let sha = if j.sha1.is_empty() { None } else { Some(j.sha1.as_str()) };
                this.download("", &j.url, &data.join(&j.path), &j.name, None, sha).await?;
                let n = done.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                this.progress(&id, n, total, &format!("Modpack files {n} / {total}"));
                Ok::<(), String>(())
            });
        }
        while let Some(r) = set.join_next().await {
            match r {
                Ok(Ok(())) => {}
                Ok(Err(e)) => {
                    set.abort_all();
                    return Err(e);
                }
                Err(e) => {
                    set.abort_all();
                    return Err(e.to_string());
                }
            }
        }

        // config files etc.: `overrides/`, then `server-overrides/` on top
        let (pack_path, data_dir) = (pack.clone(), data.clone());
        tokio::task::spawn_blocking(move || -> Result<(), String> {
            let f = std::fs::File::open(&pack_path).map_err(|e| e.to_string())?;
            let mut z = zip::ZipArchive::new(f).map_err(|e| format!("The modpack file is damaged: {e}"))?;
            for prefix in ["overrides/", "server-overrides/"] {
                for i in 0..z.len() {
                    let mut entry = z.by_index(i).map_err(|e| e.to_string())?;
                    let Some(path) = entry.enclosed_name() else { continue };
                    let full = path.to_string_lossy().replace('\\', "/");
                    let Some(rest) = full.strip_prefix(prefix) else { continue };
                    if rest.is_empty() {
                        continue;
                    }
                    let out = data_dir.join(rest);
                    if entry.is_dir() {
                        std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
                        continue;
                    }
                    if let Some(parent) = out.parent() {
                        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                    }
                    let mut o = std::fs::File::create(&out).map_err(|e| e.to_string())?;
                    std::io::copy(&mut entry, &mut o).map_err(|e| e.to_string())?;
                }
            }
            Ok(())
        })
        .await
        .map_err(|e| e.to_string())??;

        let _ = std::fs::remove_file(&pack);
        let port = self.free_port();
        let motd = format!("{} - hosted with Nyx", meta.name);
        self.set_properties(id, vec![("server-port".into(), port.to_string()), ("motd".into(), motd)])?;
        Ok(())
    }

    // ----- server from an existing instance -----

    /// Creates a server from an instance of the launcher: same Minecraft version and loader, the mods a server can run,
    /// the config folders and, if wanted, one of its worlds (it becomes the world of the server).
    /// The result has `skippedMods`: the mods that were left out because they only work on the client.
    pub async fn create_from_instance(
        self: &Arc<Self>,
        name: &str,
        game_dir: PathBuf,
        software: &str,
        mc_version: &str,
        memory_mb: u32,
        world: Option<String>,
    ) -> Result<Value, String> {
        let name = clean_name(name)?;
        if !["fabric", "forge", "neoforge", "vanilla"].contains(&software) {
            return Err("This mod loader does not work on Nyx servers. Use an instance with Fabric, Forge, NeoForge or Vanilla.".into());
        }
        if !is_release(mc_version) {
            return Err("Only instances with a Minecraft release version can become a server".into());
        }
        if !(512..=65536).contains(&memory_mb) {
            return Err("The memory must be between 512 MB and 64 GB".into());
        }
        let world = world.filter(|w| !w.is_empty());
        if let Some(w) = &world {
            if w.contains('/') || w.contains('\\') || w.contains('\0') || w == "." || w == ".." {
                return Err("Unknown world".into());
            }
            if !game_dir.join("saves").join(w).join("level.dat").is_file() {
                return Err("This world was not found in the instance".into());
            }
        }
        let id = new_id();
        self.begin(&id, "installing")?;
        let result = self.build_from_instance(&id, &name, &game_dir, software, mc_version, memory_mb, world).await;
        self.clear(&id);
        match result {
            Ok(skipped) => {
                self.emit_status(&id, json!({}));
                let mut v = self.get(&id)?;
                if let Value::Object(m) = &mut v {
                    m.insert("skippedMods".into(), json!(skipped));
                }
                Ok(v)
            }
            Err(e) => {
                let _ = std::fs::remove_dir_all(self.dir(&id));
                Err(e)
            }
        }
    }

    async fn build_from_instance(
        self: &Arc<Self>,
        id: &str,
        name: &str,
        game_dir: &Path,
        software: &str,
        mc_version: &str,
        memory_mb: u32,
        world: Option<String>,
    ) -> Result<Vec<String>, String> {
        let data = self.dir(id).join("data");
        std::fs::create_dir_all(&data).map_err(|e| e.to_string())?;
        let mut meta = Meta {
            id: id.to_string(),
            name: name.to_string(),
            software: software.to_string(),
            mc_version: mc_version.to_string(),
            build: String::new(),
            memory_mb,
            java_path: String::new(),
            extra_args: String::new(),
            java_major: 0,
            created: now(),
            last_started: 0,
            backup: BackupCfg::default(),
        };
        self.install_jar(&mut meta, None).await?;
        self.save(&meta)?;

        let modded = software != "vanilla";
        let mut skipped: Vec<String> = Vec::new();
        let mods_src = game_dir.join("mods");
        if modded && mods_src.is_dir() {
            let src = mods_src.clone();
            let found = tokio::task::spawn_blocking(move || -> Result<Vec<(String, String)>, String> {
                let mut out = Vec::new();
                for entry in std::fs::read_dir(&src).map_err(|e| e.to_string())? {
                    let entry = entry.map_err(|e| e.to_string())?;
                    let fname = entry.file_name().to_string_lossy().into_owned();
                    // disabled mods (.jar.disabled) and sub folders stay behind
                    if !fname.to_lowercase().ends_with(".jar") || !entry.path().is_file() {
                        continue;
                    }
                    let bytes = std::fs::read(entry.path()).map_err(|e| e.to_string())?;
                    let mut h = Sha1::new();
                    h.update(&bytes);
                    out.push((fname, hex(&h.finalize())));
                }
                Ok(out)
            })
            .await
            .map_err(|e| e.to_string())??;

            // mods that Modrinth lists as client only would stop the server from starting; without an answer all are copied
            let hashes: Vec<String> = found.iter().map(|f| f.1.clone()).collect();
            let client_only = self.client_only_hashes(&hashes).await.unwrap_or_default();
            let total = found.len() as u64;
            let dst = data.join("mods");
            std::fs::create_dir_all(&dst).map_err(|e| e.to_string())?;
            for (i, (fname, sha)) in found.iter().enumerate() {
                if client_only.contains(sha) {
                    skipped.push(fname.clone());
                    continue;
                }
                tokio::fs::copy(mods_src.join(fname), dst.join(fname)).await.map_err(|e| e.to_string())?;
                let n = i as u64 + 1;
                self.progress(id, n, total, &format!("Mods {n} / {total}"));
            }
        }

        self.progress(id, 0, 0, "Copying files");
        let (from, to) = (game_dir.to_path_buf(), data.clone());
        tokio::task::spawn_blocking(move || -> Result<(), String> {
            if modded {
                for sub in ["config", "defaultconfigs", "kubejs", "scripts"] {
                    let dir = from.join(sub);
                    if dir.is_dir() {
                        copy_dir_all(&dir, &to.join(sub))?;
                    }
                }
            }
            if let Some(w) = world {
                copy_dir_all(&from.join("saves").join(&w), &to.join("world"))?;
            }
            Ok(())
        })
        .await
        .map_err(|e| e.to_string())??;

        let port = self.free_port();
        let motd = format!("{} - hosted with Nyx", meta.name);
        self.set_properties(id, vec![("server-port".into(), port.to_string()), ("motd".into(), motd)])?;
        Ok(skipped)
    }

    /// The sha1 hashes of those mods that Modrinth lists as unsupported on servers.
    async fn client_only_hashes(&self, hashes: &[String]) -> Result<HashSet<String>, String> {
        if hashes.is_empty() {
            return Ok(HashSet::new());
        }
        let body = serde_json::to_vec(&json!({ "hashes": hashes, "algorithm": "sha1" })).map_err(|e| e.to_string())?;
        let r = self
            .client
            .post("https://api.modrinth.com/v2/version_files")
            .header("User-Agent", UA)
            .header("Content-Type", "application/json")
            .body(body)
            .send()
            .await
            .map_err(net_err)?;
        if !r.status().is_success() {
            return Err(format!("Modrinth answered with HTTP {}", r.status().as_u16()));
        }
        let map: Value = serde_json::from_slice(&r.bytes().await.map_err(net_err)?).map_err(|e| e.to_string())?;
        let mut by_project: HashMap<String, Vec<String>> = HashMap::new();
        if let Some(o) = map.as_object() {
            for (hash, v) in o {
                let p = s(v, "project_id");
                if !p.is_empty() {
                    by_project.entry(p).or_default().push(hash.clone());
                }
            }
        }
        let ids: Vec<String> = by_project.keys().cloned().collect();
        let mut out = HashSet::new();
        for chunk in ids.chunks(100) {
            let url = format!("https://api.modrinth.com/v2/projects?ids={}", urlenc(&serde_json::to_string(chunk).unwrap_or_default()));
            let list = self.get_json(&url).await?;
            for p in list.as_array().cloned().unwrap_or_default() {
                if p["server_side"].as_str() == Some("unsupported") {
                    if let Some(hs) = by_project.get(&s(&p, "id")) {
                        out.extend(hs.iter().cloned());
                    }
                }
            }
        }
        Ok(out)
    }

    /// Another Minecraft version of the same software (worlds and settings stay). Going back to an older version can damage worlds.
    pub async fn change_version(self: &Arc<Self>, id: &str, mc_version: &str) -> Result<Value, String> {
        let mut meta = self.load(id)?;
        if !is_release(mc_version) {
            return Err("Choose a Minecraft version".into());
        }
        self.begin(id, "installing")?;
        meta.mc_version = mc_version.to_string();
        let result = self.install_jar(&mut meta, None).await.and_then(|_| self.save(&meta));
        self.clear(id);
        self.emit_status(id, json!({}));
        result?;
        self.get(id)
    }

    pub fn update(&self, id: &str, name: Option<String>, memory_mb: Option<u32>, java_path: Option<String>, extra_args: Option<String>) -> Result<Value, String> {
        let mut m = self.load(id)?;
        if let Some(n) = name {
            m.name = clean_name(&n)?;
        }
        if let Some(mem) = memory_mb {
            if !(512..=65536).contains(&mem) {
                return Err("The memory must be between 512 MB and 64 GB".into());
            }
            m.memory_mb = mem;
        }
        if let Some(j) = java_path {
            m.java_path = j.trim().to_string();
        }
        if let Some(a) = extra_args {
            Self::check_args(&a)?;
            m.extra_args = a.trim().to_string();
        }
        self.save(&m)?;
        Ok(self.view(&m))
    }

    pub fn delete(&self, id: &str) -> Result<(), String> {
        self.load(id)?;
        if self.state_of(id) != "stopped" {
            return Err("Stop the server first".into());
        }
        std::fs::remove_dir_all(self.dir(id)).map_err(|e| e.to_string())?;
        self.st().logs.remove(id);
        Ok(())
    }

    pub fn set_eula(&self, id: &str, accept: bool) -> Result<(), String> {
        self.load(id)?;
        let text = format!(
            "#By changing the setting below to TRUE you are indicating your agreement to the Minecraft EULA (https://aka.ms/MinecraftEULA).\neula={accept}\n"
        );
        write_atomic(&self.dir(id).join("data").join("eula.txt"), text.as_bytes())
    }

    // ----- plugins and mods from Modrinth -----

    fn read_content(&self, id: &str) -> Vec<Content> {
        std::fs::read(self.dir(id).join("content.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn write_content(&self, id: &str, list: &[Content]) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(list).map_err(|e| e.to_string())?;
        write_atomic(&self.dir(id).join("content.json"), &bytes)
    }

    fn content_dir(&self, id: &str, kind: &str) -> PathBuf {
        self.dir(id).join("data").join(kind)
    }

    /// The newest release for this server's Minecraft version and loaders (beta/alpha if there is no release).
    /// With `any_version` a build for another Minecraft version is used when none exists for this one.
    /// The flag in the result tells whether the build is listed for this Minecraft version.
    async fn latest_version(&self, meta: &Meta, project_id: &str, any_version: bool) -> Result<Option<(Value, bool)>, String> {
        let (loaders, _) = content_info(&meta.software).ok_or("Vanilla servers cannot use plugins or mods")?;
        let base = format!("https://api.modrinth.com/v2/project/{}/version?loaders={}", urlenc(project_id), urlenc(&serde_json::to_string(loaders).unwrap_or_default()));
        let pick = |v: &Value| -> Option<Value> {
            let arr = v.as_array()?;
            arr.iter().find(|x| x["version_type"] == "release").or_else(|| arr.first()).cloned()
        };
        let exact = self.get_json(&format!("{base}&game_versions={}", urlenc(&serde_json::to_string(&[&meta.mc_version]).unwrap_or_default()))).await?;
        if let Some(v) = pick(&exact) {
            return Ok(Some((v, true)));
        }
        if any_version {
            let all = self.get_json(&base).await?;
            return Ok(pick(&all).map(|v| (v, false)));
        }
        Ok(None)
    }

    pub async fn content_search(&self, id: &str, query: &str, offset: u32, any_version: bool) -> Result<Value, String> {
        let meta = self.load(id)?;
        let (loaders, kind) = content_info(&meta.software).ok_or("Vanilla servers cannot use plugins or mods. Create a Paper or Fabric server instead.")?;
        // plugins are "plugin" projects on Modrinth, older ones are "mod" projects with a plugin loader
        let types = if kind == "plugins" { json!(["project_type:plugin", "project_type:mod"]) } else { json!(["project_type:mod"]) };
        let mut facets = vec![types, Value::Array(loaders.iter().map(|l| json!(format!("categories:{l}"))).collect())];
        if !any_version {
            facets.push(json!([format!("versions:{}", meta.mc_version)]));
        }
        if kind == "mods" {
            facets.push(json!(["server_side:required", "server_side:optional", "server_side:unknown"]));
        }
        let q = query.trim();
        let url = format!(
            "https://api.modrinth.com/v2/search?query={}&facets={}&limit=20&offset={}&index={}",
            urlenc(q),
            urlenc(&Value::Array(facets).to_string()),
            offset.min(9900),
            if q.is_empty() { "downloads" } else { "relevance" },
        );
        let v = self.get_json(&url).await?;
        let hits: Vec<Value> = v["hits"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|h| {
                        json!({
                            "project_id": s(h, "project_id"), "slug": s(h, "slug"), "title": s(h, "title"),
                            "description": s(h, "description"), "icon_url": h["icon_url"].as_str(), "downloads": h["downloads"].as_u64().unwrap_or(0),
                            "author": s(h, "author"),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(json!({ "hits": hits, "total_hits": v["total_hits"].as_u64().unwrap_or(0) }))
    }

    /// Installs (or updates) a project together with the projects it requires. Returns what was added.
    pub async fn content_install(&self, id: &str, project_id: &str, any_version: bool) -> Result<Vec<Value>, String> {
        let meta = self.load(id)?;
        let (_, kind) = content_info(&meta.software).ok_or("Vanilla servers cannot use plugins or mods")?;
        if !valid_project_id(project_id) {
            return Err("Unknown project".into());
        }
        let _guard = self.content_lock.lock().await;
        let dir = self.content_dir(id, kind);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut list = self.read_content(id);
        let mut queue: VecDeque<(String, bool)> = VecDeque::from([(project_id.to_string(), false)]);
        let mut seen: HashSet<String> = HashSet::new();
        let mut added: Vec<Value> = Vec::new();
        while let Some((pid, is_dep)) = queue.pop_front() {
            if !seen.insert(pid.clone()) || (is_dep && list.iter().any(|c| c.project_id == pid)) {
                continue;
            }
            if seen.len() > 25 {
                return Err("This project needs too many other projects".into());
            }
            let Some((ver, exact)) = self.latest_version(&meta, &pid, any_version).await? else {
                let what = if is_dep { format!("A required project ({pid})") } else { "This project".to_string() };
                return Err(format!("{what} has no version for {} {}", srvlabel(&meta.software), meta.mc_version));
            };
            for d in ver["dependencies"].as_array().cloned().unwrap_or_default() {
                if d["dependency_type"] == "required" {
                    if let Some(p) = d["project_id"].as_str().filter(|p| valid_project_id(p)) {
                        queue.push_back((p.to_string(), true));
                    }
                }
            }
            let files = ver["files"].as_array().cloned().unwrap_or_default();
            let file = files.iter().find(|f| f["primary"] == true).or_else(|| files.first()).ok_or("The version has no file")?;
            let name = s(file, "filename");
            let url = s(file, "url");
            if !valid_jar_name(&name) {
                return Err(format!("\"{name}\" is not a plugin or mod file (.jar)"));
            }
            if !url.starts_with("https://cdn.modrinth.com/") {
                return Err("The download address is not from Modrinth".into());
            }
            let sha1 = s(&file["hashes"], "sha1");
            self.download("", &url, &dir.join(&name), &name, None, Some(&sha1).filter(|h| !h.is_empty()).map(|h| h.as_str())).await?;
            let info = self.get_json(&format!("https://api.modrinth.com/v2/project/{}", urlenc(&pid))).await.unwrap_or(Value::Null);
            if let Some(pos) = list.iter().position(|c| c.project_id == pid) {
                let old = list.remove(pos);
                if old.file != name && valid_jar_name(&old.file) {
                    let _ = std::fs::remove_file(dir.join(&old.file));
                }
            }
            let title = Some(s(&info, "title")).filter(|t| !t.is_empty()).unwrap_or_else(|| name.clone());
            let entry = Content {
                project_id: pid.clone(),
                slug: s(&info, "slug"),
                title,
                icon_url: s(&info, "icon_url"),
                version_id: s(&ver, "id"),
                version_number: s(&ver, "version_number"),
                file: name,
                dependency: is_dep,
            };
            let mut shown = json!(entry);
            shown["exact"] = json!(exact);
            added.push(shown);
            list.push(entry);
            self.write_content(id, &list)?;
        }
        Ok(added)
    }

    /// Installed plugins/mods: the ones from Modrinth plus every other .jar in the folder.
    pub fn content_list(&self, id: &str) -> Result<Vec<Value>, String> {
        let meta = self.load(id)?;
        let Some((_, kind)) = content_info(&meta.software) else { return Ok(Vec::new()) };
        let dir = self.content_dir(id, kind);
        let tracked = self.read_content(id);
        let mut out: Vec<Value> = Vec::new();
        let mut known: HashSet<String> = HashSet::new();
        for c in &tracked {
            if dir.join(&c.file).is_file() {
                known.insert(c.file.clone());
                let mut v = json!(c);
                v["manual"] = json!(false);
                out.push(v);
            }
        }
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if valid_jar_name(&name) && !known.contains(&name) {
                    out.push(json!({ "project_id": "", "title": name.trim_end_matches(".jar"), "file": name, "version_number": "", "manual": true, "dependency": false, "icon_url": "" }));
                }
            }
        }
        out.sort_by_key(|v| s(v, "title").to_lowercase());
        Ok(out)
    }

    pub async fn content_remove(&self, id: &str, file: &str) -> Result<(), String> {
        let meta = self.load(id)?;
        let (_, kind) = content_info(&meta.software).ok_or("Vanilla servers cannot use plugins or mods")?;
        if !valid_jar_name(file) {
            return Err("Unknown file".into());
        }
        if self.state_of(id) != "stopped" {
            return Err("Stop the server first: its files are in use".into());
        }
        let _guard = self.content_lock.lock().await;
        std::fs::remove_file(self.content_dir(id, kind).join(file)).map_err(|e| e.to_string())?;
        let mut list = self.read_content(id);
        list.retain(|c| c.file != file);
        self.write_content(id, &list)
    }

    /// Projects from Modrinth that have a newer version for this server.
    pub async fn content_updates(&self, id: &str) -> Result<Vec<Value>, String> {
        let meta = self.load(id)?;
        let mut out = Vec::new();
        for c in self.read_content(id) {
            if let Ok(Some((v, _))) = self.latest_version(&meta, &c.project_id, true).await {
                if s(&v, "id") != c.version_id {
                    out.push(json!({ "project_id": c.project_id, "title": c.title, "version_number": s(&v, "version_number") }));
                }
            }
        }
        Ok(out)
    }

    // ----- run -----

    pub fn start(self: &Arc<Self>, id: &str) -> Result<(), String> {
        let meta = self.load(id)?;
        if !self.eula_ok(id) {
            return Err("Accept the Minecraft EULA first".into());
        }
        if needs_installer(&meta.software) {
            let data = self.dir(id).join("data");
            let ok = if uses_args_file(&meta.software, &meta.mc_version) {
                data.join(args_file(&meta.software, &meta.mc_version, &meta.build)).is_file()
            } else {
                forge_launch_jar(&data, &meta.build).is_some()
            };
            if !ok {
                return Err("The server files are missing. Use \"Change version\" to install them again.".into());
            }
        } else if !self.dir(id).join("data").join("server.jar").is_file() {
            return Err("server.jar is missing. Use \"Change version\" to download it again.".into());
        }
        let lines = self.props_lines(id);
        let port: u16 = prop_get(&lines, "server-port").and_then(|p| p.trim().parse().ok()).unwrap_or(25565);
        if !port_free(port) {
            return Err(format!("Port {port} is already used by another program or server. Change the port in the settings."));
        }
        self.begin(id, "preparing")?;
        self.st().logs.remove(id);
        let this = self.clone();
        tokio::spawn(async move {
            let id = meta.id.clone();
            if let Err(e) = this.run(meta).await {
                this.log(&id, &format!("[Nyx] {e}"));
                this.clear(&id);
                this.emit_status(&id, json!({ "message": e, "error": true }));
            }
        });
        Ok(())
    }

    async fn run(self: &Arc<Self>, mut meta: Meta) -> Result<(), String> {
        let id = meta.id.clone();
        let java = self.ensure_java(&id, &meta).await?;
        let data = self.dir(&id).join("data");
        self.log(&id, &format!("[Nyx] Starting {} {} with {}", meta.software, meta.mc_version, java.display()));

        let mut cmd = tokio::process::Command::new(&java);
        cmd.current_dir(&data)
            .arg(format!("-Xms{}M", meta.memory_mb.min(1024)))
            .arg(format!("-Xmx{}M", meta.memory_mb))
            .arg("-Dfile.encoding=UTF-8");
        for a in meta.extra_args.split_whitespace() {
            cmd.arg(a);
        }
        if needs_installer(&meta.software) && uses_args_file(&meta.software, &meta.mc_version) {
            cmd.arg(format!("@{}", args_file(&meta.software, &meta.mc_version, &meta.build)));
        } else if needs_installer(&meta.software) {
            let jar = forge_launch_jar(&data, &meta.build).ok_or("The Forge server file is missing. Use \"Change version\" to install it again.")?;
            cmd.arg("-jar").arg(jar);
        } else {
            cmd.arg("-jar").arg("server.jar");
        }
        cmd.arg("nogui")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);
        let mut child = cmd.spawn().map_err(|e| format!("Could not start Java: {e}"))?;

        let mut stdin = child.stdin.take();
        let out = child.stdout.take();
        let err = child.stderr.take();
        let (tx, mut rx) = mpsc::unbounded_channel::<Cmd>();
        {
            let mut g = self.st();
            g.run.insert(id.clone(), Run { tx });
            g.state.insert(id.clone(), "starting".into());
            g.players.insert(id.clone(), Vec::new());
        }
        self.emit_status(&id, json!({}));
        meta.last_started = now();
        let _ = self.save(&meta);

        let mut readers = Vec::new();
        if let Some(o) = out {
            readers.push(tokio::spawn(pump(self.clone(), id.clone(), o)));
        }
        if let Some(e) = err {
            readers.push(tokio::spawn(pump(self.clone(), id.clone(), e)));
        }

        let mut closed = false;
        let status = loop {
            tokio::select! {
                s = child.wait() => break s.ok(),
                c = rx.recv(), if !closed => match c {
                    Some(Cmd::Line(l)) => {
                        if let Some(si) = stdin.as_mut() {
                            let _ = si.write_all(format!("{l}\n").as_bytes()).await;
                            let _ = si.flush().await;
                        }
                    }
                    Some(Cmd::Kill) => { let _ = child.kill().await; }
                    None => closed = true,
                },
            }
        };
        for r in readers {
            let _ = r.await;
        }
        let requested = self.state_of(&id) == "stopping";
        let code = status.and_then(|s| s.code());
        let crashed = !requested && status.map(|s| !s.success()).unwrap_or(true);
        self.log(&id, &format!("[Nyx] The server stopped (exit code {}).", code.map_or("?".to_string(), |c| c.to_string())));
        self.clear(&id);
        self.emit_status(&id, json!({ "code": code, "crashed": crashed }));
        Ok(())
    }

    fn sender(&self, id: &str) -> Option<mpsc::UnboundedSender<Cmd>> {
        self.st().run.get(id).map(|r| r.tx.clone())
    }

    /// Asks the server to save and stop. After 60 seconds without success the process is killed.
    pub fn stop(self: &Arc<Self>, id: &str) -> Result<(), String> {
        let Some(tx) = self.sender(id) else {
            return Err("The server is not running".into());
        };
        if self.state_of(id) == "stopping" {
            return Ok(());
        }
        self.set_state(id, "stopping");
        let _ = tx.send(Cmd::Line("stop".into()));
        let this = self.clone();
        let id = id.to_string();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(60)).await;
            if this.state_of(&id) == "stopping" {
                if let Some(tx) = this.sender(&id) {
                    this.log(&id, "[Nyx] The server did not stop in time, it is being killed.");
                    let _ = tx.send(Cmd::Kill);
                }
            }
        });
        Ok(())
    }

    pub fn kill(&self, id: &str) -> Result<(), String> {
        match self.sender(id) {
            Some(tx) => {
                self.set_state(id, "stopping");
                let _ = tx.send(Cmd::Kill);
                Ok(())
            }
            None => Err("The server is not running".into()),
        }
    }

    pub fn send(&self, id: &str, line: &str) -> Result<(), String> {
        let line = line.trim().trim_start_matches('/');
        if line.is_empty() || line.contains('\n') || line.contains('\r') {
            return Err("Enter one command".into());
        }
        match self.sender(id) {
            Some(tx) => {
                self.log(id, &format!("> {line}"));
                let _ = tx.send(Cmd::Line(line.to_string()));
                Ok(())
            }
            None => Err("The server is not running".into()),
        }
    }

    // ----- backups and restarts -----

    fn backups_dir(&self, id: &str) -> PathBuf {
        self.dir(id).join("backups")
    }

    /// The folder with the backups of a server (for "Open folder").
    pub fn backups_path(&self, id: &str) -> Result<PathBuf, String> {
        if !valid_id(id) {
            return Err("Unknown server".into());
        }
        Ok(self.backups_dir(id))
    }

    fn level_name(&self, id: &str) -> String {
        serverbackup::safe_level(&prop_get(&self.props_lines(id), "level-name").unwrap_or_default())
    }

    /// One backup, restore or restart at a time per server.
    fn claim(&self, id: &str) -> Result<(), String> {
        if !self.st().busy.insert(id.to_string()) {
            return Err("A backup, restore or restart of this server is already running".into());
        }
        Ok(())
    }

    fn release(&self, id: &str) {
        self.st().busy.remove(id);
    }

    pub fn set_timezone(&self, minutes_east: i32) {
        self.tz_minutes.store(minutes_east.clamp(-14 * 60, 14 * 60), Ordering::Relaxed);
    }

    /// Changes the backup and restart settings (only the keys that are given).
    pub fn set_backup(&self, id: &str, v: &Value) -> Result<Value, String> {
        let mut m = self.load(id)?;
        let c = &mut m.backup;
        if let Some(b) = v["onRestart"].as_bool() {
            c.on_restart = b;
        }
        if let Some(n) = v["intervalHours"].as_u64() {
            if n > 168 {
                return Err("Choose at most one backup per week".into());
            }
            c.interval_hours = n as u32;
        }
        if let Some(n) = v["keep"].as_u64() {
            if !(1..=100).contains(&n) {
                return Err("Keep between 1 and 100 backups".into());
            }
            c.keep = n as u32;
        }
        if let Some(t) = v["restartAt"].as_str() {
            let t = t.trim();
            c.restart_at = match (t.is_empty(), parse_hhmm(t)) {
                (true, _) => String::new(),
                (false, Some(min)) => format!("{:02}:{:02}", min / 60, min % 60),
                (false, None) => return Err("Enter the time as HH:MM, for example 04:00".into()),
            };
        }
        if let Some(b) = v["restartWarn"].as_bool() {
            c.restart_warn = b;
        }
        self.save(&m)?;
        Ok(self.view(&m))
    }

    pub fn backups(&self, id: &str) -> Result<Vec<Value>, String> {
        self.load(id)?;
        Ok(serverbackup::list(&self.backups_dir(id)).iter().map(|b| b.to_json()).collect())
    }

    pub fn backup_delete(&self, id: &str, name: &str) -> Result<(), String> {
        self.load(id)?;
        serverbackup::delete(&self.backups_dir(id), name)
    }

    /// Backs up the world now. A running server is asked to save first and kept from writing while the
    /// files are copied (`save-off`, `save-all flush`, `save-on`), so the backup is consistent.
    pub async fn backup_now(self: &Arc<Self>, id: &str, label: &str) -> Result<Value, String> {
        self.load(id)?;
        self.claim(id)?;
        let result = self.backup_inner(id, label).await;
        self.release(id);
        result
    }

    async fn backup_inner(self: &Arc<Self>, id: &str, label: &str) -> Result<Value, String> {
        let meta = self.load(id)?;
        let state = self.state_of(id);
        if state != "running" && state != "stopped" {
            return Err("Wait until the server has started or stopped".into());
        }
        let hot = state == "running";
        let (data, backups, level) = (self.dir(id).join("data"), self.backups_dir(id), self.level_name(id));
        (self.emit)("server-backup", json!({ "id": id, "state": "start", "label": label }));
        self.log(id, "[Nyx] Backing up the world…");
        if hot {
            let before = self.st().saves.get(id).copied().unwrap_or(0);
            let _ = self.send(id, "save-off");
            let _ = self.send(id, "save-all flush");
            let mut waited = 0;
            while self.st().saves.get(id).copied().unwrap_or(0) <= before && waited < 600 {
                tokio::time::sleep(Duration::from_millis(100)).await;
                waited += 1;
            }
            if self.st().saves.get(id).copied().unwrap_or(0) <= before {
                let _ = self.send(id, "save-on");
                let e = "The server did not confirm that it saved the world".to_string();
                self.log(id, &format!("[Nyx] Backup failed: {e}"));
                (self.emit)("server-backup", json!({ "id": id, "state": "error", "message": e }));
                return Err(e);
            }
        }
        let label_owned = label.to_string();
        let (d, b, l) = (data.clone(), backups.clone(), level.clone());
        let made = tokio::task::spawn_blocking(move || serverbackup::create(&d, &b, &l, &label_owned, now()))
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);
        if hot {
            let _ = self.send(id, "save-on");
        }
        match made {
            Ok(b) => {
                let removed = serverbackup::prune(&backups, meta.backup.keep as usize);
                self.log(id, &format!("[Nyx] Backup saved: {} ({} MB)", b.name, b.size / (1024 * 1024)));
                (self.emit)("server-backup", json!({ "id": id, "state": "done", "name": b.name, "removed": removed }));
                let mut v = b.to_json();
                v["removed"] = json!(removed);
                Ok(v)
            }
            Err(e) => {
                self.log(id, &format!("[Nyx] Backup failed: {e}"));
                (self.emit)("server-backup", json!({ "id": id, "state": "error", "message": e }));
                Err(e)
            }
        }
    }

    /// Puts a backup back. The server must be stopped. The world as it is now is backed up first ("safety").
    pub async fn backup_restore(self: &Arc<Self>, id: &str, name: &str) -> Result<(), String> {
        self.load(id)?;
        if self.state_of(id) != "stopped" {
            return Err("Stop the server before putting a backup back".into());
        }
        if !serverbackup::valid_name(name) || !self.backups_dir(id).join(name).is_file() {
            return Err("Unknown backup".into());
        }
        self.claim(id)?;
        let (data, backups, level) = (self.dir(id).join("data"), self.backups_dir(id), self.level_name(id));
        let result: Result<(), String> = async {
            if !serverbackup::world_dirs(&data, &level).is_empty() {
                self.backup_inner(id, "safety").await?;
            }
            let name = name.to_string();
            tokio::task::spawn_blocking(move || serverbackup::restore(&data, &backups, &name))
                .await
                .map_err(|e| e.to_string())??;
            Ok(())
        }
        .await;
        self.release(id);
        match &result {
            Ok(()) => {
                self.log(id, &format!("[Nyx] Backup {name} was put back."));
                (self.emit)("server-backup", json!({ "id": id, "state": "restored", "name": name }));
            }
            Err(e) => (self.emit)("server-backup", json!({ "id": id, "state": "error", "message": e })),
        }
        result
    }

    /// Stops the server, backs up the world if that is switched on and starts it again.
    /// `warn` tells the players one minute before (for the scheduled restart).
    pub fn restart(self: &Arc<Self>, id: &str, warn: bool) -> Result<(), String> {
        let meta = self.load(id)?;
        if self.state_of(id) != "running" {
            return Err("The server is not running".into());
        }
        self.claim(id)?;
        let (this, id) = (self.clone(), id.to_string());
        tokio::spawn(async move {
            let result = this.restart_inner(&id, meta.backup.on_restart, warn).await;
            this.release(&id);
            if let Err(e) = result {
                this.log(&id, &format!("[Nyx] Restart failed: {e}"));
                this.emit_status(&id, json!({ "message": e, "error": true }));
            }
        });
        Ok(())
    }

    async fn restart_inner(self: &Arc<Self>, id: &str, backup: bool, warn: bool) -> Result<(), String> {
        if warn {
            for (text, wait) in [("Server restart in 1 minute", 30u64), ("Server restart in 30 seconds", 20), ("Server restart in 10 seconds", 10)] {
                let _ = self.send(id, &format!("say {text}"));
                tokio::time::sleep(Duration::from_secs(wait)).await;
                if self.state_of(id) != "running" {
                    return Err("The server stopped before the restart".into());
                }
            }
        }
        self.log(id, "[Nyx] Restarting the server…");
        self.stop(id)?;
        // stop() kills the process after 60 seconds, so this ends in time
        let mut waited = 0;
        while self.state_of(id) != "stopped" && waited < 1500 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            waited += 1;
        }
        if self.state_of(id) != "stopped" {
            return Err("The server did not stop".into());
        }
        if backup {
            if let Err(e) = self.backup_inner(id, "restart").await {
                self.log(id, &format!("[Nyx] The backup failed, the server starts anyway: {e}"));
            }
        }
        // the port needs a moment to be free again
        tokio::time::sleep(Duration::from_secs(2)).await;
        self.start(id)
    }

    /// Called every 30 seconds: scheduled restarts and backups of running servers.
    pub async fn tick(self: &Arc<Self>) {
        let ids: Vec<String> = std::fs::read_dir(self.servers_dir())
            .map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| valid_id(n)).collect())
            .unwrap_or_default();
        let t = now();
        let local = t as i64 + i64::from(self.tz_minutes.load(Ordering::Relaxed)) * 60;
        let (day, minute) = (local.div_euclid(86_400), (local.rem_euclid(86_400) / 60) as u32);
        for id in ids {
            if self.state_of(&id) != "running" || self.st().busy.contains(&id) {
                continue;
            }
            let Ok(meta) = self.load(&id) else { continue };
            let c = &meta.backup;
            if parse_hhmm(&c.restart_at) == Some(minute) && self.st().restart_day.get(&id) != Some(&day) {
                self.st().restart_day.insert(id.clone(), day);
                self.log(&id, "[Nyx] Scheduled restart");
                let _ = self.restart(&id, c.restart_warn);
                continue;
            }
            if c.interval_hours > 0 {
                let last = serverbackup::list(&self.backups_dir(&id)).first().map(|b| b.time).unwrap_or(0);
                let tried = self.st().last_try.get(&id).copied().unwrap_or(0);
                if t.saturating_sub(last.max(tried)) >= u64::from(c.interval_hours) * 3600 {
                    self.st().last_try.insert(id.clone(), t);
                    let this = self.clone();
                    tokio::spawn(async move {
                        let _ = this.backup_now(&id, "auto").await;
                    });
                }
            }
        }
    }

    /// Called when Nyx closes: stops every server cleanly (they save the world), kills what does not stop in time.
    pub async fn shutdown_all(&self, wait: Duration) {
        let ids: Vec<String> = self.st().run.keys().cloned().collect();
        if ids.is_empty() {
            return;
        }
        for id in &ids {
            if let Some(tx) = self.sender(id) {
                self.st().state.insert(id.clone(), "stopping".into());
                let _ = tx.send(Cmd::Line("stop".into()));
            }
        }
        let deadline = std::time::Instant::now() + wait;
        while std::time::Instant::now() < deadline && !self.st().run.is_empty() {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let left: Vec<String> = self.st().run.keys().cloned().collect();
        for id in left {
            if let Some(tx) = self.sender(&id) {
                let _ = tx.send(Cmd::Kill);
            }
        }
        tokio::time::sleep(Duration::from_millis(1500)).await;
    }

    pub fn has_running(&self) -> bool {
        !self.st().state.is_empty()
    }

    /// The address of this PC in the local network (no data is sent, the socket only picks the right network card).
    pub fn local_ip() -> Option<String> {
        let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
        sock.connect("8.8.8.8:80").ok()?;
        let ip = sock.local_addr().ok()?.ip();
        if ip.is_loopback() || ip.is_unspecified() {
            None
        } else {
            Some(ip.to_string())
        }
    }
}

async fn pump<R: AsyncRead + Unpin>(this: Arc<Servers>, id: String, r: R) {
    let mut br = BufReader::new(r);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match br.read_until(b'\n', &mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(_) => this.on_line(&id, &String::from_utf8_lossy(&buf)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_sort_and_filter() {
        let mut v = vec!["1.8".to_string(), "1.21.10".to_string(), "1.21.9".to_string(), "26.1".to_string()];
        v.sort_by(|a, b| cmp_versions(b, a));
        assert_eq!(v, ["26.1", "1.21.10", "1.21.9", "1.8"]);
        assert!(is_release("1.21.4"));
        assert!(!is_release("1.21-pre1"));
        assert!(!is_release("24w10a"));
    }

    #[test]
    fn java_rules() {
        assert_eq!(java_for_version("1.21.1"), 21);
        assert_eq!(java_for_version("1.20.4"), 17);
        assert_eq!(java_for_version("1.20.5"), 21);
        assert_eq!(java_for_version("1.16.5"), 8);
        assert_eq!(java_for_version("26.1"), 25);
        assert_eq!(runtime_major(16), 17);
        assert!(java_acceptable(21, 21));
        assert!(java_acceptable(21, 17));
        assert!(!java_acceptable(17, 21));
        assert!(!java_acceptable(17, 8));
    }

    #[test]
    fn properties_roundtrip() {
        let mut lines = vec!["#comment".to_string(), "server-port=25565".to_string(), "motd = Hello".to_string()];
        assert_eq!(prop_get(&lines, "motd").as_deref(), Some("Hello"));
        prop_set(&mut lines, "server-port", "25570");
        prop_set(&mut lines, "motd", "Grüße § \\ x");
        assert_eq!(prop_get(&lines, "server-port").as_deref(), Some("25570"));
        assert_eq!(prop_get(&lines, "motd").as_deref(), Some("Grüße § \\ x"));
        assert!(lines.iter().any(|l| l.contains("\\u00fc")));
        prop_set(&mut lines, "pvp", "false");
        assert_eq!(lines.last().unwrap(), "pvp=false");
    }

    #[test]
    fn content_names() {
        assert!(valid_jar_name("LuckPerms-Bukkit-5.4.jar"));
        assert!(!valid_jar_name("../evil.jar"));
        assert!(!valid_jar_name("a/b.jar"));
        assert!(!valid_jar_name("a\\b.jar"));
        assert!(!valid_jar_name("note.txt"));
        assert!(valid_project_id("fabric-api") && !valid_project_id("a b") && !valid_project_id(""));
        assert_eq!(urlenc("[[\"a\"]]"), "%5B%5B%22a%22%5D%5D");
        assert!(content_info("vanilla").is_none() && content_info("fabric").unwrap().1 == "mods");
        assert_eq!(content_info("neoforge").unwrap().0, &["neoforge"]);
        assert_eq!(content_info("forge").unwrap().1, "mods");
    }

    #[test]
    fn forge_helpers() {
        assert_eq!(neoforge_mc("21.1.172").as_deref(), Some("1.21.1"));
        assert_eq!(neoforge_mc("21.0.5-beta").as_deref(), Some("1.21"));
        assert_eq!(neoforge_mc("20.4.237").as_deref(), Some("1.20.4"));
        assert_eq!(neoforge_mc("47.1.0"), None);
        assert_eq!(neoforge_mc("26.1.2.76").as_deref(), Some("26.1.2"));
        assert_eq!(neoforge_mc("26.1.0.10-beta").as_deref(), Some("26.1"));
        assert_eq!(neoforge_mc("26.2.0.0-alpha.1+snapshot-1"), None);
        assert!(installer_mc_ok("forge", "26.1") && installer_mc_ok("forge", "1.20.1") && installer_mc_ok("forge", "1.7.10"));
        assert!(installer_mc_ok("forge", "1.12.2") && installer_mc_ok("forge", "1.16.5") && !installer_mc_ok("forge", "1.7.2"));
        assert!(installer_mc_ok("neoforge", "1.20.1") && installer_mc_ok("neoforge", "1.20.2") && installer_mc_ok("neoforge", "26.1"));
        assert!(!installer_mc_ok("neoforge", "1.19.4") && !installer_mc_ok("neoforge", "1.20"));
        assert!(uses_args_file("forge", "1.17.1") && uses_args_file("forge", "26.1") && uses_args_file("neoforge", "1.20.1"));
        assert!(!uses_args_file("forge", "1.16.5") && !uses_args_file("forge", "1.12.2"));
        assert!(args_file("neoforge", "1.20.1", "47.1.106").contains("neoforged/forge/1.20.1-47.1.106/"));
        assert_eq!(mc_minor("1.20.1"), 20);
        assert_eq!(maven_versions("<a><version>1.0</version><version> 2.0 </version></a>"), vec!["1.0", "2.0"]);
        assert!(args_file("forge", "1.20.1", "47.3.0").starts_with("libraries/net/minecraftforge/forge/1.20.1-47.3.0/"));
        assert!(args_file("neoforge", "1.21.1", "21.1.172").contains("neoforged/neoforge/21.1.172/"));
        assert!(needs_installer("forge") && needs_installer("neoforge") && !needs_installer("fabric"));
    }

    #[test]
    fn ansi_and_paths() {
        assert_eq!(strip_ansi("\u{1b}[32mDone\u{1b}[0m"), "Done");
        assert!(safe_relative(Path::new("jdk-21/bin/java")).is_some());
        assert!(safe_relative(Path::new("jdk-21/../../x")).is_none());
        assert!(safe_relative(Path::new("jdk-21")).is_none());
    }
}
