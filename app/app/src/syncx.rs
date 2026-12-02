//! Instance sync: what is copied from one instance into another, with a preview before anything is
//! written, a snapshot of every file that gets replaced (so the sync can be undone) and a server list
//! that is merged instead of replaced.
//!
//! The module only knows folders and the `instanceSync` part of settings.json, not the launcher.

use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

// ---------------------------------------------------------------------------------------------
// categories
// ---------------------------------------------------------------------------------------------

/// Which lines of options.txt belong to a part of the game settings.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum LineSet {
    Keys,
    Video,
    Sound,
}

#[derive(Clone, Copy, Debug)]
enum Item {
    /// A file or a folder, copied as it is.
    Whole(&'static str),
    /// Only some lines of options.txt.
    Lines(&'static str, LineSet),
    /// servers.dat: merged with the target's list or copied, depending on the setting.
    Servers(&'static str),
}

/// Every category with what it contains inside the game folder.
const CATEGORIES: &[(&str, &[Item])] = &[
    ("options", &[Item::Whole("options.txt"), Item::Whole("optionsof.txt")]),
    ("options_keys", &[Item::Lines("options.txt", LineSet::Keys)]),
    ("options_video", &[Item::Lines("options.txt", LineSet::Video), Item::Whole("optionsof.txt")]),
    ("options_sound", &[Item::Lines("options.txt", LineSet::Sound)]),
    ("servers", &[Item::Servers("servers.dat")]),
    ("resourcepacks", &[Item::Whole("resourcepacks")]),
    ("shaders", &[Item::Whole("shaderpacks"), Item::Whole("optionsshaders.txt")]),
    ("config", &[Item::Whole("config")]),
    ("mods", &[Item::Whole("mods")]),
    ("saves", &[Item::Whole("saves")]),
];

/// Categories that can be synced automatically. Mods and worlds are only copied by hand:
/// mods depend on the exact Minecraft version and loader, worlds are big and easy to overwrite.
pub const SYNC_CATEGORIES: &[&str] =
    &["options", "options_keys", "options_video", "options_sound", "servers", "resourcepacks", "shaders", "config"];

const VIDEO_KEYS: &[&str] = &[
    "renderDistance", "simulationDistance", "graphicsMode", "fancyGraphics", "ao", "maxFps", "enableVsync",
    "guiScale", "fov", "fovEffectScale", "gamma", "bobView", "renderClouds", "cloudStatus", "particles",
    "mipmapLevels", "biomeBlendRadius", "entityDistanceScaling", "entityShadows", "attackIndicator",
    "darknessEffectScale", "glintSpeed", "glintStrength", "damageTiltStrength", "screenEffectScale",
    "menuBackgroundBlurriness", "improvedTransparency", "cutoutLeaves", "vignette", "weatherRadius",
    "inactivityFpsLimit", "chunkSectionFadeInTime", "prioritizeChunkUpdates", "showAutosaveIndicator",
];

const SOUND_KEYS: &[&str] = &["showSubtitles", "directionalAudio", "soundDevice", "musicToast", "autoJump_sound"];

fn line_in(set: LineSet, key: &str) -> bool {
    match set {
        LineSet::Keys => key.starts_with("key_"),
        LineSet::Sound => key.starts_with("soundCategory_") || SOUND_KEYS.contains(&key),
        LineSet::Video => VIDEO_KEYS.contains(&key),
    }
}

fn category_items(key: &str) -> Option<&'static [Item]> {
    CATEGORIES.iter().find(|(k, _)| *k == key).map(|(_, i)| *i)
}

// ---------------------------------------------------------------------------------------------
// options.txt
// ---------------------------------------------------------------------------------------------

/// The `key:value` lines of `text` that belong to `set`.
fn pick_lines(text: &str, set: LineSet) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| l.split_once(':'))
        .filter(|(k, _)| line_in(set, k))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// Sets the given keys in `existing` and keeps every other line. Returns the new text and how many lines changed.
fn patch_lines(existing: &str, set: &[(String, String)]) -> (String, usize) {
    let mut lines: Vec<String> = existing.lines().map(String::from).collect();
    let mut changed = 0;
    for (key, value) in set {
        let prefix = format!("{key}:");
        let new = format!("{key}:{value}");
        match lines.iter_mut().find(|l| l.starts_with(&prefix)) {
            Some(l) => {
                if *l != new {
                    *l = new;
                    changed += 1;
                }
            }
            None => {
                lines.push(new);
                changed += 1;
            }
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    (out, changed)
}

// ---------------------------------------------------------------------------------------------
// servers.dat (uncompressed NBT): merge the server lists
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Nbt {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<u8>),
    /// Kept as the raw bytes (modified UTF-8), so nothing is changed on the way through.
    Str(Vec<u8>),
    List(u8, Vec<Nbt>),
    Compound(Vec<(Vec<u8>, Nbt)>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

struct Reader<'a> {
    b: &'a [u8],
    p: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.b.len() - self.p < n {
            return Err("the file ends too early".into());
        }
        let s = &self.b[self.p..self.p + n];
        self.p += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i64(&mut self) -> Result<i64, String> {
        Ok(i64::from_be_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn len(&mut self) -> Result<usize, String> {
        let n = self.i32()?;
        if n < 0 {
            return Err("a negative length".into());
        }
        Ok(n as usize)
    }
    fn string(&mut self) -> Result<Vec<u8>, String> {
        let n = self.u16()? as usize;
        Ok(self.take(n)?.to_vec())
    }

    fn payload(&mut self, id: u8, depth: u32) -> Result<Nbt, String> {
        if depth > 32 {
            return Err("nested too deeply".into());
        }
        Ok(match id {
            1 => Nbt::Byte(self.u8()? as i8),
            2 => Nbt::Short(self.u16()? as i16),
            3 => Nbt::Int(self.i32()?),
            4 => Nbt::Long(self.i64()?),
            5 => Nbt::Float(f32::from_bits(self.i32()? as u32)),
            6 => Nbt::Double(f64::from_bits(self.i64()? as u64)),
            7 => {
                let n = self.len()?;
                Nbt::ByteArray(self.take(n)?.to_vec())
            }
            8 => Nbt::Str(self.string()?),
            9 => {
                let t = self.u8()?;
                let n = self.len()?;
                if t == 0 && n > 0 {
                    return Err("a list of nothing".into());
                }
                // every element takes at least one byte, so a huge count is a broken file
                if n > self.b.len() - self.p && t != 0 {
                    return Err("the file ends too early".into());
                }
                let mut v = Vec::with_capacity(n.min(1024));
                for _ in 0..n {
                    v.push(self.payload(t, depth + 1)?);
                }
                Nbt::List(t, v)
            }
            10 => {
                let mut v = Vec::new();
                loop {
                    let t = self.u8()?;
                    if t == 0 {
                        break;
                    }
                    let name = self.string()?;
                    v.push((name, self.payload(t, depth + 1)?));
                }
                Nbt::Compound(v)
            }
            11 => {
                let n = self.len()?;
                if n > (self.b.len() - self.p) / 4 {
                    return Err("the file ends too early".into());
                }
                Nbt::IntArray((0..n).map(|_| self.i32()).collect::<Result<_, _>>()?)
            }
            12 => {
                let n = self.len()?;
                if n > (self.b.len() - self.p) / 8 {
                    return Err("the file ends too early".into());
                }
                Nbt::LongArray((0..n).map(|_| self.i64()).collect::<Result<_, _>>()?)
            }
            other => return Err(format!("unknown tag type {other}")),
        })
    }
}

fn tag_id(n: &Nbt) -> u8 {
    match n {
        Nbt::Byte(_) => 1,
        Nbt::Short(_) => 2,
        Nbt::Int(_) => 3,
        Nbt::Long(_) => 4,
        Nbt::Float(_) => 5,
        Nbt::Double(_) => 6,
        Nbt::ByteArray(_) => 7,
        Nbt::Str(_) => 8,
        Nbt::List(..) => 9,
        Nbt::Compound(_) => 10,
        Nbt::IntArray(_) => 11,
        Nbt::LongArray(_) => 12,
    }
}

fn write_payload(out: &mut Vec<u8>, n: &Nbt) {
    match n {
        Nbt::Byte(v) => out.push(*v as u8),
        Nbt::Short(v) => out.extend(v.to_be_bytes()),
        Nbt::Int(v) => out.extend(v.to_be_bytes()),
        Nbt::Long(v) => out.extend(v.to_be_bytes()),
        Nbt::Float(v) => out.extend(v.to_bits().to_be_bytes()),
        Nbt::Double(v) => out.extend(v.to_bits().to_be_bytes()),
        Nbt::ByteArray(v) => {
            out.extend((v.len() as i32).to_be_bytes());
            out.extend(v);
        }
        Nbt::Str(v) => {
            out.extend((v.len() as u16).to_be_bytes());
            out.extend(v);
        }
        Nbt::List(t, v) => {
            out.push(*t);
            out.extend((v.len() as i32).to_be_bytes());
            for e in v {
                write_payload(out, e);
            }
        }
        Nbt::Compound(v) => {
            for (name, e) in v {
                out.push(tag_id(e));
                out.extend((name.len() as u16).to_be_bytes());
                out.extend(name);
                write_payload(out, e);
            }
            out.push(0);
        }
        Nbt::IntArray(v) => {
            out.extend((v.len() as i32).to_be_bytes());
            for x in v {
                out.extend(x.to_be_bytes());
            }
        }
        Nbt::LongArray(v) => {
            out.extend((v.len() as i32).to_be_bytes());
            for x in v {
                out.extend(x.to_be_bytes());
            }
        }
    }
}

/// The root compound of a file: its name and content.
fn parse_root(bytes: &[u8]) -> Result<(Vec<u8>, Nbt), String> {
    let mut r = Reader { b: bytes, p: 0 };
    if r.u8()? != 10 {
        return Err("this is not a Minecraft data file (is it compressed?)".into());
    }
    let name = r.string()?;
    let root = r.payload(10, 0)?;
    Ok((name, root))
}

fn write_root(name: &[u8], root: &Nbt) -> Vec<u8> {
    let mut out = vec![10];
    out.extend((name.len() as u16).to_be_bytes());
    out.extend(name);
    write_payload(&mut out, root);
    out
}

/// The servers of a `servers` compound: the list inside the root compound.
fn servers_of(root: &Nbt) -> Option<&Vec<Nbt>> {
    match root {
        Nbt::Compound(fields) => fields.iter().find_map(|(k, v)| match (k.as_slice(), v) {
            (b"servers", Nbt::List(_, items)) => Some(items),
            _ => None,
        }),
        _ => None,
    }
}

fn server_ip(server: &Nbt) -> Option<String> {
    let Nbt::Compound(fields) = server else { return None };
    fields.iter().find_map(|(k, v)| match (k.as_slice(), v) {
        (b"ip", Nbt::Str(s)) => Some(String::from_utf8_lossy(s).trim().to_lowercase()),
        _ => None,
    })
}

/// Adds the servers of `source` that the `target` list does not have yet (compared by address).
/// The target's own servers stay as they are, in the same order. Returns the new file and the number added.
pub fn merge_servers(source: &[u8], target: &[u8]) -> Result<(Vec<u8>, usize), String> {
    let (_, src_root) = parse_root(source).map_err(|e| format!("servers.dat of the source: {e}"))?;
    let (name, mut root) = parse_root(target).map_err(|e| format!("servers.dat of the target: {e}"))?;
    let known: HashSet<String> = servers_of(&root).into_iter().flatten().filter_map(server_ip).collect();
    let mut seen = known;
    let mut fresh: Vec<Nbt> = Vec::new();
    for s in servers_of(&src_root).into_iter().flatten() {
        if let Some(ip) = server_ip(s) {
            if !ip.is_empty() && seen.insert(ip) {
                fresh.push(s.clone());
            }
        }
    }
    if fresh.is_empty() {
        return Ok((target.to_vec(), 0));
    }
    let added = fresh.len();
    let Nbt::Compound(fields) = &mut root else { return Err("servers.dat of the target is not a compound".into()) };
    match fields.iter_mut().find(|(k, _)| k.as_slice() == b"servers") {
        Some((_, Nbt::List(t, items))) => {
            *t = 10;
            items.extend(fresh);
        }
        Some(_) => return Err("servers.dat of the target has no server list".into()),
        None => fields.push((b"servers".to_vec(), Nbt::List(10, fresh))),
    }
    Ok((write_root(&name, &root), added))
}

// ---------------------------------------------------------------------------------------------
// plan: what would change
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// The target does not have it yet.
    New,
    /// The target has a different file; it is replaced.
    Replace,
    /// Lines of options.txt or servers of servers.dat are added to the target's file.
    Merge,
    /// Already the same.
    Same,
}

#[derive(Clone, Debug)]
enum Op {
    Copy(PathBuf, PathBuf),
    Write(PathBuf, Vec<u8>),
}

#[derive(Clone, Debug)]
pub struct Change {
    pub category: String,
    /// Path inside the game folder, with `/`
    pub rel: String,
    pub kind: Kind,
    pub bytes: u64,
    /// "3 settings", "2 new servers"
    pub detail: Option<String>,
    op: Op,
}

#[derive(Clone, Debug, Default)]
pub struct Opts {
    /// servers.dat: add the missing servers instead of replacing the list
    pub merge_servers: bool,
    /// File and folder names that are never copied (anywhere in the tree)
    pub skip: Vec<String>,
    /// How many snapshots are kept per instance (at least 1)
    pub keep: usize,
}

fn rel_string(p: &Path) -> String {
    p.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/")
}

/// Every file below `base/rel`, symlinks and skipped names left out. Sorted, so a preview is stable.
fn walk(base: &Path, rel: &Path, skip: &[String], out: &mut Vec<PathBuf>) {
    let path = base.join(rel);
    let Ok(meta) = std::fs::symlink_metadata(&path) else { return };
    if meta.file_type().is_symlink() {
        return;
    }
    if meta.is_file() {
        out.push(rel.to_path_buf());
    } else if meta.is_dir() {
        let Ok(rd) = std::fs::read_dir(&path) else { return };
        let mut names: Vec<_> = rd.flatten().map(|e| e.file_name()).collect();
        names.sort();
        for name in names {
            if !skip.iter().any(|s| *s == name.to_string_lossy()) {
                walk(base, &rel.join(name), skip, out);
            }
        }
    }
}

/// Reads until the buffer is full or the file ends (a single `read` may return less).
fn fill(f: &mut std::fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    use std::io::Read;
    let mut n = 0;
    while n < buf.len() {
        let got = f.read(&mut buf[n..])?;
        if got == 0 {
            break;
        }
        n += got;
    }
    Ok(n)
}

fn same_file(a: &Path, b: &Path) -> bool {
    let (Ok(ma), Ok(mb)) = (std::fs::metadata(a), std::fs::metadata(b)) else { return false };
    if ma.len() != mb.len() {
        return false;
    }
    let (Ok(mut fa), Ok(mut fb)) = (std::fs::File::open(a), std::fs::File::open(b)) else { return false };
    let (mut ba, mut bb) = (vec![0u8; 64 * 1024], vec![0u8; 64 * 1024]);
    loop {
        let (Ok(na), Ok(nb)) = (fill(&mut fa, &mut ba), fill(&mut fb, &mut bb)) else { return false };
        if na != nb || ba[..na] != bb[..nb] {
            return false;
        }
        if na == 0 {
            return true;
        }
    }
}

/// "options" already contains the three parts of it: one of them on top would be copied twice.
fn normalize(categories: &[String]) -> Vec<String> {
    let whole = categories.iter().any(|c| c == "options");
    let mut out: Vec<String> = Vec::new();
    for c in categories {
        if whole && c.starts_with("options_") {
            continue;
        }
        if !out.contains(c) {
            out.push(c.clone());
        }
    }
    out
}

/// What copying `categories` from one game folder into another would do. Nothing is written.
pub fn plan(from: &Path, to: &Path, categories: &[String], opts: &Opts) -> Result<Vec<Change>, String> {
    for key in categories {
        if category_items(key).is_none() {
            return Err(format!("Unknown category: {key}"));
        }
    }
    let mut changes: Vec<Change> = Vec::new();
    let mut claimed: HashSet<String> = HashSet::new();
    for cat in normalize(categories) {
        for item in category_items(&cat).unwrap_or(&[]) {
            match *item {
                Item::Whole(rel) => whole_changes(from, to, &cat, rel, opts, &mut claimed, &mut changes),
                Item::Servers(rel) if !opts.merge_servers => whole_changes(from, to, &cat, rel, opts, &mut claimed, &mut changes),
                Item::Servers(rel) => {
                    let (src, dst) = (from.join(rel), to.join(rel));
                    let Ok(src_bytes) = std::fs::read(&src) else { continue };
                    let bytes = src_bytes.len() as u64;
                    let Ok(dst_bytes) = std::fs::read(&dst) else {
                        changes.push(Change { category: cat.clone(), rel: rel.into(), kind: Kind::New, bytes, detail: None, op: Op::Copy(src, dst) });
                        continue;
                    };
                    let (merged, added) = merge_servers(&src_bytes, &dst_bytes)?;
                    let (kind, detail) = if added == 0 { (Kind::Same, None) } else { (Kind::Merge, Some(format!("{added} new servers"))) };
                    changes.push(Change { category: cat.clone(), rel: rel.into(), kind, bytes: merged.len() as u64, detail, op: Op::Write(dst, merged) });
                }
                Item::Lines(rel, set) => {
                    let (src, dst) = (from.join(rel), to.join(rel));
                    let Ok(src_text) = std::fs::read(&src).map(|b| String::from_utf8_lossy(&b).into_owned()) else { continue };
                    let picked = pick_lines(&src_text, set);
                    if picked.is_empty() {
                        continue;
                    }
                    let existing = std::fs::read(&dst).ok().map(|b| String::from_utf8_lossy(&b).into_owned());
                    let (text, changed) = patch_lines(existing.as_deref().unwrap_or(""), &picked);
                    let kind = match (&existing, changed) {
                        (None, _) => Kind::New,
                        (_, 0) => Kind::Same,
                        _ => Kind::Merge,
                    };
                    let detail = (kind != Kind::Same).then(|| format!("{changed} settings"));
                    changes.push(Change { category: cat.clone(), rel: rel.into(), kind, bytes: text.len() as u64, detail, op: Op::Write(dst, text.into_bytes()) });
                }
            }
        }
    }
    Ok(changes)
}

fn whole_changes(from: &Path, to: &Path, cat: &str, rel: &str, opts: &Opts, claimed: &mut HashSet<String>, out: &mut Vec<Change>) {
    let mut files = Vec::new();
    walk(from, Path::new(rel), &opts.skip, &mut files);
    for f in files {
        let rel_s = rel_string(&f);
        if !claimed.insert(rel_s.clone()) {
            continue;
        }
        let (src, dst) = (from.join(&f), to.join(&f));
        let bytes = std::fs::metadata(&src).map(|m| m.len()).unwrap_or(0);
        let kind = if !dst.is_file() {
            Kind::New
        } else if same_file(&src, &dst) {
            Kind::Same
        } else {
            Kind::Replace
        };
        out.push(Change { category: cat.to_string(), rel: rel_s, kind, bytes, detail: None, op: Op::Copy(src, dst) });
    }
}

/// The preview: per category how many files are new, replaced or the same, plus a few examples.
pub fn summarize(changes: &[Change]) -> Value {
    let mut cats: Vec<String> = Vec::new();
    for c in changes {
        if !cats.contains(&c.category) {
            cats.push(c.category.clone());
        }
    }
    let list: Vec<Value> = cats
        .iter()
        .map(|cat| {
            let mine: Vec<&Change> = changes.iter().filter(|c| &c.category == cat).collect();
            let count = |k: Kind| mine.iter().filter(|c| c.kind == k).count();
            let todo: Vec<&&Change> = mine.iter().filter(|c| c.kind != Kind::Same).collect();
            json!({
                "key": cat,
                "new": count(Kind::New),
                "changed": count(Kind::Replace) + count(Kind::Merge),
                "same": count(Kind::Same),
                "bytes": todo.iter().map(|c| c.bytes).sum::<u64>(),
                "examples": todo.iter().take(6).map(|c| match &c.detail {
                    Some(d) => format!("{} ({d})", c.rel),
                    None => c.rel.clone(),
                }).collect::<Vec<_>>(),
            })
        })
        .collect();
    let pending = changes.iter().filter(|c| c.kind != Kind::Same).count();
    json!({ "categories": list, "pending": pending, "bytes": changes.iter().filter(|c| c.kind != Kind::Same).map(|c| c.bytes).sum::<u64>() })
}

// ---------------------------------------------------------------------------------------------
// apply with snapshot, undo
// ---------------------------------------------------------------------------------------------

const SNAP_DIR: &str = ".nyx-sync";

fn now_ms() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}

fn safe_rel(rel: &str) -> bool {
    !rel.is_empty() && Path::new(rel).components().all(|c| matches!(c, Component::Normal(_)))
}

/// Last snapshot id handed out. Ids only grow, so the newest snapshot always has the largest id,
/// even when several syncs run in the same millisecond or the clock steps back.
static LAST_SNAP_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn next_snap_id() -> u128 {
    use std::sync::atomic::Ordering;
    let now = now_ms() as u64;
    let mut prev = LAST_SNAP_ID.load(Ordering::SeqCst);
    loop {
        let next = now.max(prev + 1);
        match LAST_SNAP_ID.compare_exchange(prev, next, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => return next as u128,
            Err(p) => prev = p,
        }
    }
}

/// Keeps the old version of every file right before it is replaced, so the sync can be undone.
struct Session {
    dir: Option<PathBuf>,
    to: PathBuf,
    label: String,
    replaced: Vec<String>,
    created: Vec<String>,
}

impl Session {
    fn new(to: &Path, label: &str) -> Self {
        Session { dir: None, to: to.to_path_buf(), label: label.to_string(), replaced: Vec::new(), created: Vec::new() }
    }

    fn dir(&mut self) -> Result<PathBuf, String> {
        if let Some(d) = &self.dir {
            return Ok(d.clone());
        }
        let root = self.to.join(SNAP_DIR);
        let mut id = next_snap_id();
        while root.join(id.to_string()).exists() {
            id = next_snap_id();
        }
        let d = root.join(id.to_string());
        std::fs::create_dir_all(d.join("files")).map_err(|e| format!("{}: {e}", d.display()))?;
        self.dir = Some(d.clone());
        Ok(d)
    }

    /// Call before a file is written. Files that were already handled by this session are left alone.
    fn before_write(&mut self, rel: &str) -> Result<(), String> {
        if self.replaced.iter().chain(self.created.iter()).any(|r| r == rel) {
            return Ok(());
        }
        let dst = self.to.join(rel);
        if dst.is_file() {
            let keep = self.dir()?.join("files").join(rel);
            if let Some(parent) = keep.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
            }
            std::fs::copy(&dst, &keep).map_err(|e| format!("snapshot of {rel}: {e}"))?;
            self.replaced.push(rel.to_string());
        } else {
            self.created.push(rel.to_string());
        }
        Ok(())
    }

    /// Writes the list of what was touched and removes old snapshots. `None` when nothing was written.
    fn finish(mut self, keep: usize) -> Result<Option<String>, String> {
        if self.replaced.is_empty() && self.created.is_empty() {
            return Ok(None);
        }
        let dir = self.dir()?;
        let manifest = json!({ "time": now_ms() as u64, "label": self.label, "replaced": self.replaced, "created": self.created });
        std::fs::write(dir.join("manifest.json"), manifest.to_string()).map_err(|e| e.to_string())?;
        let id = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut all = snapshot_ids(&self.to);
        while all.len() > keep.max(1) {
            let old = all.remove(0);
            let _ = std::fs::remove_dir_all(self.to.join(SNAP_DIR).join(old));
        }
        Ok(Some(id))
    }
}

/// Snapshot names, oldest first.
fn snapshot_ids(to: &Path) -> Vec<String> {
    let mut ids: Vec<(u128, String)> = std::fs::read_dir(to.join(SNAP_DIR))
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().is_dir())
                .filter_map(|e| {
                    let n = e.file_name().to_string_lossy().into_owned();
                    Some((n.parse::<u128>().ok()?, n))
                })
                .collect()
        })
        .unwrap_or_default();
    ids.sort();
    ids.into_iter().map(|(_, n)| n).collect()
}

/// One source for a sync: copy these categories from `from`.
#[derive(Clone, Debug)]
pub struct Job {
    pub from: PathBuf,
    pub categories: Vec<String>,
    /// Name of the source instance, kept in the snapshot
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Applied {
    pub files: u64,
    pub bytes: u64,
    /// The snapshot that makes it undoable; `None` when nothing changed
    pub snapshot: Option<String>,
}

/// Preview of several jobs into one target. Later jobs are planned on the original target, so a file that
/// two jobs touch can show up twice; the numbers are meant for a preview only.
pub fn plan_jobs(to: &Path, jobs: &[Job], opts: &Opts) -> Result<Vec<Change>, String> {
    let mut all = Vec::new();
    for j in jobs {
        all.extend(plan(&j.from, to, &j.categories, opts)?);
    }
    Ok(all)
}

/// Copies the jobs one after the other into `to`. Everything that is replaced is kept in one snapshot.
pub fn apply_jobs(to: &Path, jobs: &[Job], opts: &Opts) -> Result<Applied, String> {
    let label = jobs.iter().map(|j| j.label.as_str()).collect::<Vec<_>>().join(", ");
    let mut session = Session::new(to, &label);
    let mut done = Applied::default();
    for job in jobs {
        if job.from == to {
            return Err("Choose another instance".into());
        }
        // One category after the other, each planned right before it is written: two parts of options.txt
        // (keys and sound, say) must build on each other instead of both starting from the old file.
        for cat in normalize(&job.categories) {
            for c in plan(&job.from, to, std::slice::from_ref(&cat), opts)? {
                if c.kind == Kind::Same {
                    continue;
                }
                session.before_write(&c.rel)?;
                match &c.op {
                    Op::Copy(src, dst) => {
                        if let Some(parent) = dst.parent() {
                            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
                        }
                        std::fs::copy(src, dst).map_err(|e| format!("{}: {e}", dst.display()))?;
                    }
                    Op::Write(dst, data) => {
                        if let Some(parent) = dst.parent() {
                            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
                        }
                        std::fs::write(dst, data).map_err(|e| format!("{}: {e}", dst.display()))?;
                    }
                }
                done.files += 1;
                done.bytes += c.bytes;
            }
        }
    }
    done.snapshot = session.finish(opts.keep)?;
    Ok(done)
}

/// The snapshots of an instance, newest first.
pub fn list_snapshots(to: &Path) -> Vec<Value> {
    let mut out = Vec::new();
    for id in snapshot_ids(to).into_iter().rev() {
        let Ok(text) = std::fs::read_to_string(to.join(SNAP_DIR).join(&id).join("manifest.json")) else { continue };
        let Ok(m) = serde_json::from_str::<Value>(&text) else { continue };
        let count = |k: &str| m[k].as_array().map(|a| a.len()).unwrap_or(0);
        out.push(json!({ "id": id, "time": m["time"], "label": m["label"], "replaced": count("replaced"), "created": count("created") }));
    }
    out
}

#[derive(Debug, PartialEq, Eq)]
pub struct Undone {
    pub restored: usize,
    pub removed: usize,
    pub label: String,
}

/// Puts the files of a snapshot (the newest one if `id` is `None`) back and removes what the sync created.
/// `Ok(None)` when there is no snapshot.
pub fn undo(to: &Path, id: Option<&str>) -> Result<Option<Undone>, String> {
    let ids = snapshot_ids(to);
    let Some(id) = id.map(str::to_string).or_else(|| ids.last().cloned()) else { return Ok(None) };
    if !ids.contains(&id) {
        return Err("This snapshot does not exist any more".into());
    }
    let dir = to.join(SNAP_DIR).join(&id);
    let text = std::fs::read_to_string(dir.join("manifest.json")).map_err(|e| format!("snapshot: {e}"))?;
    let m: Value = serde_json::from_str(&text).map_err(|e| format!("snapshot: {e}"))?;
    let list = |k: &str| -> Vec<String> { m[k].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect() };
    let (replaced, created) = (list("replaced"), list("created"));
    if replaced.iter().chain(created.iter()).any(|r| !safe_rel(r)) {
        return Err("The snapshot lists a path outside the instance".into());
    }
    let mut restored = 0;
    for rel in &replaced {
        let dst = to.join(rel);
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::copy(dir.join("files").join(rel), &dst).map_err(|e| format!("{rel}: {e}"))?;
        restored += 1;
    }
    let mut removed = 0;
    for rel in &created {
        let file = to.join(rel);
        if file.is_file() && std::fs::remove_file(&file).is_ok() {
            removed += 1;
            // leave no empty folders behind
            let mut parent = file.parent();
            while let Some(p) = parent {
                if p == to || std::fs::remove_dir(p).is_err() {
                    break;
                }
                parent = p.parent();
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    Ok(Some(Undone { restored, removed, label: m["label"].as_str().unwrap_or("").to_string() }))
}

// ---------------------------------------------------------------------------------------------
// settings.json > instanceSync
// ---------------------------------------------------------------------------------------------

/// Copy these categories from `source`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncPlan {
    pub source: String,
    pub categories: Vec<String>,
}

/// The sources and what each of them delivers. Every category has its own source if one is chosen for it,
/// otherwise the default source applies. Empty when syncing is off.
/// `skip_config` leaves the mod settings out, so a modpack keeps the config it ships with.
pub fn plans(doc: &Value, skip_config: bool) -> Vec<SyncPlan> {
    let s = &doc["instanceSync"];
    let default = s["source"].as_str().unwrap_or("").trim();
    let Some(chosen) = s["categories"].as_array() else { return Vec::new() };
    let mut out: Vec<SyncPlan> = Vec::new();
    for key in SYNC_CATEGORIES {
        if skip_config && *key == "config" {
            continue;
        }
        if !chosen.iter().any(|c| c.as_str() == Some(*key)) {
            continue;
        }
        let source = s["sources"][*key].as_str().map(str::trim).filter(|v| !v.is_empty()).unwrap_or(default);
        if source.is_empty() {
            continue;
        }
        match out.iter_mut().find(|p| p.source == source) {
            Some(p) => p.categories.push(key.to_string()),
            None => out.push(SyncPlan { source: source.to_string(), categories: vec![key.to_string()] }),
        }
    }
    out
}

/// "Never sync" is switched on for this instance.
pub fn never(doc: &Value, id: &str) -> bool {
    doc["instanceSync"]["never"].as_array().is_some_and(|a| a.iter().any(|v| v.as_str() == Some(id)))
}

/// Whether the instance takes part in syncing: not switched off and inside the chosen targets
/// (all instances, a hand-picked list, one group or one tag).
pub fn is_target(doc: &Value, id: &str) -> bool {
    if never(doc, id) {
        return false;
    }
    let t = &doc["instanceSync"]["targets"];
    let meta = &doc["instances"][id];
    match t["mode"].as_str().unwrap_or("all") {
        "selected" => t["ids"].as_array().is_some_and(|a| a.iter().any(|v| v.as_str() == Some(id))),
        "group" => t["group"].as_str().is_some_and(|g| !g.is_empty() && meta["group"].as_str() == Some(g)),
        "tag" => t["tag"].as_str().is_some_and(|tag| !tag.is_empty() && meta["tags"].as_array().is_some_and(|a| a.iter().any(|v| v.as_str() == Some(tag)))),
        _ => true,
    }
}

/// Whether every start of an instance first takes over the synced settings.
pub fn before_launch(doc: &Value) -> bool {
    doc["instanceSync"]["beforeLaunch"].as_bool().unwrap_or(false)
}

/// What happens when the game ends: `off`, `ask` (preview first) or `auto`.
pub fn after_exit(doc: &Value) -> &'static str {
    match doc["instanceSync"]["afterExit"].as_str() {
        Some("ask") => "ask",
        Some("auto") => "auto",
        _ => "off",
    }
}

/// The sync at the end of a game goes the other way: from the instance just played into the source.
pub fn reverse(doc: &Value) -> bool {
    doc["instanceSync"]["reverse"].as_bool().unwrap_or(false)
}

/// The shared sync (Modrinth style, no source) is the default. `mode` = "main" switches to the old source model.
pub fn shared(doc: &Value) -> bool {
    doc["instanceSync"]["mode"].as_str() != Some("main")
}

/// Whether the instance takes part in the shared sync (switched on in its options or in Settings).
pub fn joined(doc: &Value, id: &str) -> bool {
    doc["instanceSync"]["joined"].as_array().is_some_and(|a| a.iter().any(|v| v.as_str() == Some(id)))
}

/// The categories of the shared sync. `options` is replaced by its three line-wise parts, so an
/// options.txt is never overwritten as a whole. Mod settings stay out for modpack instances.
pub fn shared_categories(doc: &Value, is_modpack: bool) -> Vec<String> {
    let Some(chosen) = doc["instanceSync"]["categories"].as_array() else { return Vec::new() };
    let has = |k: &str| {
        chosen.iter().any(|c| c.as_str() == Some(k))
            || (k.starts_with("options_") && chosen.iter().any(|c| c.as_str() == Some("options")))
    };
    let mut out = Vec::new();
    for k in SYNC_CATEGORIES {
        if *k == "options" || (is_modpack && *k == "config") || !has(*k) {
            continue;
        }
        out.push(k.to_string());
    }
    out
}

/// Server list: add the missing servers (default) or replace the list.
pub fn merge_servers_setting(doc: &Value) -> bool {
    doc["instanceSync"]["serverList"].as_str() != Some("replace")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nyx-syncx-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn put(base: &Path, rel: &str, text: &str) {
        let p = base.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn cats(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn opts() -> Opts {
        Opts { merge_servers: true, skip: vec!["session.lock".into()], keep: 5 }
    }

    /// A servers.dat with the given (name, ip) servers.
    fn servers_dat(list: &[(&str, &str)]) -> Vec<u8> {
        let items: Vec<Nbt> = list
            .iter()
            .map(|(n, ip)| {
                Nbt::Compound(vec![
                    (b"name".to_vec(), Nbt::Str(n.as_bytes().to_vec())),
                    (b"ip".to_vec(), Nbt::Str(ip.as_bytes().to_vec())),
                    (b"hidden".to_vec(), Nbt::Byte(0)),
                ])
            })
            .collect();
        let t = if items.is_empty() { 0 } else { 10 };
        write_root(b"", &Nbt::Compound(vec![(b"servers".to_vec(), Nbt::List(t, items))]))
    }

    fn names(bytes: &[u8]) -> Vec<String> {
        let (_, root) = parse_root(bytes).unwrap();
        servers_of(&root)
            .unwrap()
            .iter()
            .map(|s| match s {
                Nbt::Compound(f) => f.iter().find_map(|(k, v)| match (k.as_slice(), v) {
                    (b"name", Nbt::Str(s)) => Some(String::from_utf8_lossy(s).into_owned()),
                    _ => None,
                }).unwrap(),
                _ => unreachable!(),
            })
            .collect()
    }

    #[test]
    fn nbt_round_trip_is_exact() {
        let bytes = servers_dat(&[("Hypixel", "mc.hypixel.net"), ("Mein Server é", "10.0.0.2:25566")]);
        let (name, root) = parse_root(&bytes).unwrap();
        assert_eq!(write_root(&name, &root), bytes);
    }

    #[test]
    fn nbt_rejects_garbage() {
        assert!(parse_root(&[1, 2, 3]).is_err());
        assert!(parse_root(&[10, 0, 0, 9, 10, 0xff, 0xff, 0xff, 0xff]).is_err());
        let ok = servers_dat(&[("a", "b")]);
        assert!(parse_root(&ok[..ok.len() - 3]).is_err());
    }

    #[test]
    fn merges_servers_by_address() {
        let src = servers_dat(&[("Hypixel", "mc.hypixel.net"), ("Freund", "Friend.example.com"), ("Doppelt", " MC.HYPIXEL.NET ")]);
        let dst = servers_dat(&[("Mein Hypixel", "mc.hypixel.net"), ("Lokal", "localhost")]);
        let (merged, added) = merge_servers(&src, &dst).unwrap();
        assert_eq!(added, 1);
        assert_eq!(names(&merged), vec!["Mein Hypixel", "Lokal", "Freund"]);
        // nothing new: the target file stays byte for byte
        let (same, none) = merge_servers(&src, &merged).unwrap();
        assert_eq!((none, same), (0, merged.clone()));
        // an empty target list gets the type of its entries
        let (into_empty, n) = merge_servers(&src, &servers_dat(&[])).unwrap();
        assert_eq!((n, names(&into_empty).len()), (2, 2));
    }

    #[test]
    fn options_can_be_split_into_keys_video_and_sound() {
        let src = tmp("opt-src");
        let dst = tmp("opt-dst");
        put(&src, "options.txt", "fov:90.0\nkey_key.jump:key.keyboard.x\nsoundCategory_master:0.3\nlang:de_de\nrenderDistance:24\n");
        put(&dst, "options.txt", "fov:70.0\nkey_key.jump:key.keyboard.space\nsoundCategory_master:1.0\nlang:en_us\nrenderDistance:8\n");
        let changes = plan(&src, &dst, &cats(&["options_keys"]), &opts()).unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].kind, Kind::Merge);
        assert_eq!(changes[0].detail.as_deref(), Some("1 settings"));
        apply_jobs(&dst, &[Job { from: src.clone(), categories: cats(&["options_keys", "options_sound"]), label: "A".into() }], &opts()).unwrap();
        let text = std::fs::read_to_string(dst.join("options.txt")).unwrap();
        assert!(text.contains("key_key.jump:key.keyboard.x"));
        assert!(text.contains("soundCategory_master:0.3"));
        // video and language stay
        assert!(text.contains("fov:70.0") && text.contains("renderDistance:8") && text.contains("lang:en_us"));
        apply_jobs(&dst, &[Job { from: src.clone(), categories: cats(&["options_video"]), label: "A".into() }], &opts()).unwrap();
        let text = std::fs::read_to_string(dst.join("options.txt")).unwrap();
        assert!(text.contains("fov:90.0") && text.contains("renderDistance:24") && text.contains("lang:en_us"));
        // the whole file contains the parts: they are not copied twice
        let both = plan(&src, &dst, &cats(&["options", "options_keys"]), &opts()).unwrap();
        assert_eq!(both.iter().filter(|c| c.rel == "options.txt").count(), 1);
    }

    #[test]
    fn preview_counts_new_changed_and_same_without_writing() {
        let src = tmp("pre-src");
        let dst = tmp("pre-dst");
        put(&src, "resourcepacks/a.zip", "AAA");
        put(&src, "resourcepacks/b.zip", "BBB");
        put(&src, "resourcepacks/c.zip", "CCC");
        put(&src, "resourcepacks/session.lock", "x");
        put(&dst, "resourcepacks/a.zip", "AAA");
        put(&dst, "resourcepacks/b.zip", "old");
        let changes = plan(&src, &dst, &cats(&["resourcepacks"]), &opts()).unwrap();
        let s = summarize(&changes);
        let cat = &s["categories"][0];
        assert_eq!((cat["new"].as_u64(), cat["changed"].as_u64(), cat["same"].as_u64()), (Some(1), Some(1), Some(1)));
        assert_eq!(s["pending"], 2);
        assert_eq!(std::fs::read_to_string(dst.join("resourcepacks/b.zip")).unwrap(), "old");
        assert!(!dst.join("resourcepacks/c.zip").exists());
        assert!(!dst.join(SNAP_DIR).exists());
    }

    #[test]
    fn apply_snapshots_and_undo_restores() {
        let src = tmp("und-src");
        let dst = tmp("und-dst");
        put(&src, "options.txt", "fov:90.0\n");
        put(&src, "config/mod.toml", "new");
        put(&src, "config/extra/deep.toml", "deep");
        put(&dst, "options.txt", "fov:70.0\n");
        put(&dst, "config/mod.toml", "mine");
        put(&dst, "config/own.toml", "keep me");
        let job = Job { from: src.clone(), categories: cats(&["options", "config"]), label: "Main".into() };
        let done = apply_jobs(&dst, &[job.clone()], &opts()).unwrap();
        assert_eq!(done.files, 3);
        assert!(done.snapshot.is_some());
        assert_eq!(std::fs::read_to_string(dst.join("config/mod.toml")).unwrap(), "new");
        assert!(dst.join("config/extra/deep.toml").exists());
        let snaps = list_snapshots(&dst);
        assert_eq!(snaps.len(), 1);
        assert_eq!((snaps[0]["replaced"].as_u64(), snaps[0]["created"].as_u64()), (Some(2), Some(1)));
        assert_eq!(snaps[0]["label"], "Main");

        // a second run has nothing to do and keeps no empty snapshot
        let again = apply_jobs(&dst, &[job], &opts()).unwrap();
        assert_eq!((again.files, again.snapshot), (0, None));
        assert_eq!(list_snapshots(&dst).len(), 1);

        let undone = undo(&dst, None).unwrap().unwrap();
        assert_eq!((undone.restored, undone.removed), (2, 1));
        assert_eq!(std::fs::read_to_string(dst.join("options.txt")).unwrap(), "fov:70.0\n");
        assert_eq!(std::fs::read_to_string(dst.join("config/mod.toml")).unwrap(), "mine");
        assert_eq!(std::fs::read_to_string(dst.join("config/own.toml")).unwrap(), "keep me");
        assert!(!dst.join("config/extra").exists(), "empty folders of created files are removed");
        assert!(list_snapshots(&dst).is_empty());
        assert_eq!(undo(&dst, None).unwrap(), None);
    }

    #[test]
    fn only_the_newest_snapshots_are_kept() {
        let src = tmp("keep-src");
        let dst = tmp("keep-dst");
        let o = Opts { keep: 2, ..opts() };
        for n in 0..4 {
            put(&src, "options.txt", &format!("fov:{n}\n"));
            apply_jobs(&dst, &[Job { from: src.clone(), categories: cats(&["options"]), label: format!("run{n}") }], &o).unwrap();
        }
        let snaps = list_snapshots(&dst);
        assert_eq!(snaps.len(), 2);
        assert_eq!(snaps[0]["label"], "run3");
    }

    #[test]
    fn server_merge_is_undoable_and_replace_mode_replaces() {
        let src = tmp("srv-src");
        let dst = tmp("srv-dst");
        std::fs::write(src.join("servers.dat"), servers_dat(&[("Neu", "new.example.com")])).unwrap();
        let mine = servers_dat(&[("Meins", "mine.example.com")]);
        std::fs::write(dst.join("servers.dat"), &mine).unwrap();
        let job = Job { from: src.clone(), categories: cats(&["servers"]), label: "S".into() };
        apply_jobs(&dst, &[job.clone()], &opts()).unwrap();
        assert_eq!(names(&std::fs::read(dst.join("servers.dat")).unwrap()), vec!["Meins", "Neu"]);
        undo(&dst, None).unwrap();
        assert_eq!(std::fs::read(dst.join("servers.dat")).unwrap(), mine);
        apply_jobs(&dst, &[job], &Opts { merge_servers: false, ..opts() }).unwrap();
        assert_eq!(names(&std::fs::read(dst.join("servers.dat")).unwrap()), vec!["Neu"]);
        // no servers.dat in the target yet: copied
        let fresh = tmp("srv-fresh");
        apply_jobs(&fresh, &[Job { from: src, categories: cats(&["servers"]), label: "S".into() }], &opts()).unwrap();
        assert_eq!(names(&std::fs::read(fresh.join("servers.dat")).unwrap()), vec!["Neu"]);
    }

    #[test]
    fn two_sources_in_one_snapshot() {
        let a = tmp("two-a");
        let b = tmp("two-b");
        let dst = tmp("two-dst");
        put(&a, "options.txt", "fov:90.0\nkey_key.jump:key.keyboard.x\n");
        put(&b, "options.txt", "fov:50.0\nrenderDistance:32\nkey_key.jump:key.keyboard.z\n");
        put(&dst, "options.txt", "fov:70.0\nrenderDistance:8\nkey_key.jump:key.keyboard.space\n");
        let jobs = [
            Job { from: a.clone(), categories: cats(&["options_keys"]), label: "A".into() },
            Job { from: b.clone(), categories: cats(&["options_video"]), label: "B".into() },
        ];
        let done = apply_jobs(&dst, &jobs, &opts()).unwrap();
        let text = std::fs::read_to_string(dst.join("options.txt")).unwrap();
        assert!(text.contains("key_key.jump:key.keyboard.x"), "keys come from A");
        assert!(text.contains("fov:50.0") && text.contains("renderDistance:32"), "video comes from B");
        assert_eq!(list_snapshots(&dst).len(), 1, "one snapshot for both");
        assert_eq!(list_snapshots(&dst)[0]["label"], "A, B");
        assert!(done.snapshot.is_some());
        undo(&dst, None).unwrap();
        assert_eq!(std::fs::read_to_string(dst.join("options.txt")).unwrap(), "fov:70.0\nrenderDistance:8\nkey_key.jump:key.keyboard.space\n");
    }

    #[test]
    fn refuses_unknown_categories_and_the_same_folder() {
        let a = tmp("ref-a");
        assert!(plan(&a, &a, &cats(&["bogus"]), &opts()).is_err());
        assert!(apply_jobs(&a, &[Job { from: a.clone(), categories: cats(&["options"]), label: "x".into() }], &opts()).is_err());
    }

    #[test]
    fn undo_refuses_paths_outside_the_instance() {
        let dst = tmp("evil");
        let snap = dst.join(SNAP_DIR).join("1");
        std::fs::create_dir_all(snap.join("files")).unwrap();
        std::fs::write(snap.join("manifest.json"), r#"{"time":1,"label":"x","replaced":["../outside.txt"],"created":[]}"#).unwrap();
        assert!(undo(&dst, None).is_err());
    }

    #[test]
    fn sources_per_category_and_default() {
        let mut d = json!({ "instanceSync": { "source": "main", "categories": ["options_keys", "servers", "config", "mods"], "sources": { "servers": "friend", "config": "" } } });
        let p = plans(&d, false);
        assert_eq!(p, vec![
            SyncPlan { source: "main".into(), categories: vec!["options_keys".into(), "config".into()] },
            SyncPlan { source: "friend".into(), categories: vec!["servers".into()] },
        ]);
        assert_eq!(plans(&d, true)[0].categories, vec!["options_keys"]);
        // no default source: only the categories that have their own
        d["instanceSync"]["source"] = json!("");
        assert_eq!(plans(&d, false), vec![SyncPlan { source: "friend".into(), categories: vec!["servers".into()] }]);
        d["instanceSync"]["categories"] = json!([]);
        assert!(plans(&d, false).is_empty());
    }

    #[test]
    fn targets_by_mode_never_group_and_tag() {
        let mut d = json!({
            "instanceSync": { "targets": { "mode": "all", "ids": ["a"], "group": "g1", "tag": "pvp" }, "never": ["z"] },
            "instances": { "a": { "group": "g1", "tags": ["pvp"] }, "b": { "group": "g2", "tags": [] }, "z": { "group": "g1", "tags": ["pvp"] } }
        });
        assert!(is_target(&d, "a") && is_target(&d, "b") && !is_target(&d, "z") && is_target(&d, "unknown"));
        d["instanceSync"]["targets"]["mode"] = json!("selected");
        assert!(is_target(&d, "a") && !is_target(&d, "b"));
        d["instanceSync"]["targets"]["mode"] = json!("group");
        assert!(is_target(&d, "a") && !is_target(&d, "b") && !is_target(&d, "z"));
        d["instanceSync"]["targets"]["mode"] = json!("tag");
        assert!(is_target(&d, "a") && !is_target(&d, "b"));
        d["instanceSync"]["targets"]["group"] = json!("");
        d["instanceSync"]["targets"]["mode"] = json!("group");
        assert!(!is_target(&d, "a"), "an empty group matches nothing");
    }

    #[test]
    fn shared_categories_expand_options_and_skip_config_for_modpacks() {
        let d = json!({ "instanceSync": { "categories": ["options", "servers", "config"] } });
        assert_eq!(shared_categories(&d, false), cats(&["options_keys", "options_video", "options_sound", "servers", "config"]));
        assert_eq!(shared_categories(&d, true), cats(&["options_keys", "options_video", "options_sound", "servers"]));
        assert!(shared(&json!({})) && !shared(&json!({ "instanceSync": { "mode": "main" } })));
        assert!(joined(&json!({ "instanceSync": { "joined": ["a"] } }), "a") && !joined(&json!({}), "a"));
    }

    #[test]
    fn timing_settings_have_safe_defaults() {
        let d = json!({ "instanceSync": {} });
        assert_eq!((after_exit(&d), reverse(&d), before_launch(&d), merge_servers_setting(&d)), ("off", false, false, true));
        let d = json!({ "instanceSync": { "afterExit": "ask", "reverse": true, "serverList": "replace" } });
        assert_eq!((after_exit(&d), reverse(&d), merge_servers_setting(&d)), ("ask", true, false));
        assert_eq!(after_exit(&json!({ "instanceSync": { "afterExit": "sometimes" } })), "off");
    }
}