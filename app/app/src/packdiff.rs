//! What a modpack update changes: added, changed and removed mods, other files of the pack and the
//! game and loader versions. Nothing is installed.
//!
//! A `.mrpack` is a zip file with a `modrinth.index.json` (the mods) and an `overrides` folder (configs and
//! other files). Downloading two whole packs just for a preview would be slow, so only the end of each
//! file is requested (the zip's central directory) and then the one entry with the index.

use serde_json::{json, Value};
use std::collections::HashMap;

const API: &str = "https://api.modrinth.com/v2";
/// How much of the end of a pack is requested first. The central directory is usually inside.
const TAIL: u64 = 128 * 1024;
/// A server that ignores range requests sends the whole file: refuse packs bigger than this.
const MAX_WHOLE: u64 = 300 * 1024 * 1024;
const MAX_INDEX: u64 = 16 * 1024 * 1024;
/// Entries of a list that are sent to the window (the rest is counted)
const LIST_LIMIT: usize = 400;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

// ---------------------------------------------------------------------------------------------
// zip: central directory and one entry
// ---------------------------------------------------------------------------------------------

fn le16(b: &[u8], p: usize) -> u16 {
    u16::from_le_bytes([b[p], b[p + 1]])
}

fn le32(b: &[u8], p: usize) -> u32 {
    u32::from_le_bytes([b[p], b[p + 1], b[p + 2], b[p + 3]])
}

#[derive(Debug, PartialEq, Eq)]
pub struct Eocd {
    pub cd_offset: u64,
    pub cd_size: u64,
}

/// The "end of central directory" record at the end of the file.
pub fn parse_eocd(tail: &[u8]) -> Result<Eocd, String> {
    let sig = [0x50, 0x4b, 0x05, 0x06];
    let p = tail.windows(4).rposition(|w| w == sig).ok_or("this is not a zip file")?;
    if p + 22 > tail.len() {
        return Err("the end of the zip file is cut off".into());
    }
    let (size, offset) = (le32(tail, p + 12), le32(tail, p + 16));
    if le16(tail, p + 10) == 0xFFFF || size == 0xFFFF_FFFF || offset == 0xFFFF_FFFF {
        return Err("zip64 packs cannot be previewed".into());
    }
    Ok(Eocd { cd_offset: offset as u64, cd_size: size as u64 })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub offset: u64,
    pub comp_size: u64,
    pub crc: u32,
    pub method: u16,
}

pub fn parse_central(cd: &[u8]) -> Result<Vec<Entry>, String> {
    let mut out = Vec::new();
    let mut p = 0;
    while p + 46 <= cd.len() && le32(cd, p) == 0x0201_4b50 {
        let (nlen, elen, clen) = (le16(cd, p + 28) as usize, le16(cd, p + 30) as usize, le16(cd, p + 32) as usize);
        if p + 46 + nlen > cd.len() {
            return Err("the file list of the zip is broken".into());
        }
        out.push(Entry {
            name: String::from_utf8_lossy(&cd[p + 46..p + 46 + nlen]).into_owned(),
            offset: le32(cd, p + 42) as u64,
            comp_size: le32(cd, p + 20) as u64,
            crc: le32(cd, p + 16),
            method: le16(cd, p + 10),
        });
        p += 46 + nlen + elen + clen;
    }
    if out.is_empty() {
        return Err("the zip file is empty".into());
    }
    Ok(out)
}

/// The content of an entry. `data` starts at the entry's local header.
pub fn extract(entry: &Entry, data: &[u8]) -> Result<Vec<u8>, String> {
    use std::io::Read;
    if data.len() < 30 || le32(data, 0) != 0x0403_4b50 {
        return Err("could not read the entry of the zip".into());
    }
    let start = 30 + le16(data, 26) as usize + le16(data, 28) as usize;
    let end = start.checked_add(entry.comp_size as usize).ok_or("broken zip entry")?;
    let comp = data.get(start..end).ok_or("the zip entry is cut off")?;
    match entry.method {
        0 => Ok(comp.to_vec()),
        8 => {
            let mut out = Vec::new();
            flate2::read::DeflateDecoder::new(comp).take(MAX_INDEX + 1).read_to_end(&mut out).map_err(err)?;
            if out.len() as u64 > MAX_INDEX {
                return Err("the index of the pack is too big".into());
            }
            Ok(out)
        }
        m => Err(format!("unsupported zip compression ({m})")),
    }
}

// ---------------------------------------------------------------------------------------------
// the index of a pack
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackFile {
    pub path: String,
    pub sha1: String,
    /// Modrinth project and version, read from the download address
    pub project: Option<String>,
    pub version: Option<String>,
}

/// `https://cdn.modrinth.com/data/<project>/versions/<version>/<file>`
fn ids_from_url(url: &str) -> (Option<String>, Option<String>) {
    let parts: Vec<&str> = url.split('/').collect();
    match parts.iter().position(|p| *p == "data") {
        Some(i) if parts.get(i + 2) == Some(&"versions") && parts.len() > i + 3 => {
            (Some(parts[i + 1].to_string()), Some(parts[i + 3].to_string()))
        }
        _ => (None, None),
    }
}

pub fn pack_files(index: &Value) -> Vec<PackFile> {
    index["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| {
            let path = f["path"].as_str()?.to_string();
            let (project, version) = f["downloads"].as_array().and_then(|d| d.first()).and_then(|u| u.as_str()).map(ids_from_url).unwrap_or((None, None));
            Some(PackFile { path, sha1: f["hashes"]["sha1"].as_str().unwrap_or("").to_string(), project, version })
        })
        .collect()
}

/// A file that does not come from Modrinth has no project: "mods/foo-1.2.jar" and "mods/foo-1.3.jar"
/// are then taken as the same mod when the name before the version number is the same.
pub fn loose_key(path: &str) -> String {
    let lower = path.to_lowercase();
    let (dir, file) = lower.rsplit_once('/').unwrap_or(("", &lower));
    let stem = file.strip_suffix(".jar").or_else(|| file.strip_suffix(".zip")).or_else(|| file.strip_suffix(".disabled")).unwrap_or(file);
    let bytes = stem.as_bytes();
    let cut = (1..bytes.len().saturating_sub(1))
        .find(|&i| matches!(bytes[i], b'-' | b'_' | b'+' | b' ') && (bytes[i + 1].is_ascii_digit() || (bytes[i + 1] == b'v' && bytes.get(i + 2).is_some_and(|c| c.is_ascii_digit()))))
        .unwrap_or(stem.len());
    format!("{dir}/{}", &stem[..cut])
}

fn key(f: &PackFile) -> String {
    match &f.project {
        Some(p) => format!("modrinth:{p}"),
        None => format!("file:{}", loose_key(&f.path)),
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ModDiff {
    pub added: Vec<PackFile>,
    pub removed: Vec<PackFile>,
    pub changed: Vec<(PackFile, PackFile)>,
}

pub fn diff_mods(old: &[PackFile], new: &[PackFile]) -> ModDiff {
    let old_by: HashMap<String, &PackFile> = old.iter().map(|f| (key(f), f)).collect();
    let new_by: HashMap<String, &PackFile> = new.iter().map(|f| (key(f), f)).collect();
    let mut d = ModDiff::default();
    for f in new {
        match old_by.get(&key(f)) {
            None => d.added.push(f.clone()),
            Some(o) if o.sha1 != f.sha1 || o.version != f.version => d.changed.push(((*o).clone(), f.clone())),
            Some(_) => {}
        }
    }
    for f in old {
        if !new_by.contains_key(&key(f)) {
            d.removed.push(f.clone());
        }
    }
    d
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct FileDiff {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub changed: Vec<String>,
}

/// The files of the `overrides` folders (configs, scripts, resource packs of the pack).
fn is_override(name: &str) -> bool {
    !name.ends_with('/') && (name.starts_with("overrides/") || name.starts_with("client-overrides/") || name.starts_with("server-overrides/"))
}

pub fn diff_overrides(old: &[Entry], new: &[Entry]) -> FileDiff {
    let old_by: HashMap<&str, u32> = old.iter().filter(|e| is_override(&e.name)).map(|e| (e.name.as_str(), e.crc)).collect();
    let mut d = FileDiff::default();
    let mut seen = std::collections::HashSet::new();
    for e in new.iter().filter(|e| is_override(&e.name)) {
        seen.insert(e.name.as_str());
        match old_by.get(e.name.as_str()) {
            None => d.added.push(e.name.clone()),
            Some(crc) if *crc != e.crc => d.changed.push(e.name.clone()),
            Some(_) => {}
        }
    }
    for e in old.iter().filter(|e| is_override(&e.name)) {
        if !seen.contains(e.name.as_str()) {
            d.removed.push(e.name.clone());
        }
    }
    for l in [&mut d.added, &mut d.removed, &mut d.changed] {
        l.sort();
    }
    d
}

/// Minecraft and loader versions that differ: `(name, from, to)`.
pub fn diff_game(old: &Value, new: &Value) -> Vec<(String, String, String)> {
    const NAMES: [(&str, &str); 5] =
        [("minecraft", "Minecraft"), ("fabric-loader", "Fabric"), ("quilt-loader", "Quilt"), ("forge", "Forge"), ("neoforge", "NeoForge")];
    let mut out = Vec::new();
    for (k, name) in NAMES {
        let (a, b) = (old["dependencies"][k].as_str(), new["dependencies"][k].as_str());
        if a != b && (a.is_some() || b.is_some()) {
            out.push((name.to_string(), a.unwrap_or("-").to_string(), b.unwrap_or("-").to_string()));
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// network
// ---------------------------------------------------------------------------------------------

async fn get_bytes(req: reqwest::RequestBuilder) -> Result<(u16, Option<u64>, Option<u64>, Vec<u8>), String> {
    let resp = req.send().await.map_err(err)?.error_for_status().map_err(err)?;
    let status = resp.status().as_u16();
    let content_length = resp.content_length();
    let total = resp.headers().get("content-range").and_then(|v| v.to_str().ok()).and_then(|v| v.rsplit('/').next()).and_then(|t| t.parse::<u64>().ok());
    if status == 200 && content_length.is_some_and(|l| l > MAX_WHOLE) {
        return Err("this pack is too big to preview".into());
    }
    let body = resp.bytes().await.map_err(err)?.to_vec();
    Ok((status, content_length, total, body))
}

async fn get_json(client: &reqwest::Client, url: &str, query: &[(&str, String)]) -> Result<Value, String> {
    let (_, _, _, body) = get_bytes(client.get(url).query(query)).await?;
    serde_json::from_slice(&body).map_err(err)
}

/// The end of a file and the length of the whole file.
async fn fetch_tail(client: &reqwest::Client, url: &str) -> Result<(Vec<u8>, u64), String> {
    let (status, _, total, body) = get_bytes(client.get(url).header("Range", format!("bytes=-{TAIL}"))).await?;
    if status == 206 {
        return Ok((body, total.ok_or("the server did not say how big the pack is")?));
    }
    let len = body.len() as u64; // a server without ranges sends everything
    Ok((body, len))
}

async fn fetch_range(client: &reqwest::Client, url: &str, start: u64, len: u64) -> Result<Vec<u8>, String> {
    let end = start + len.max(1) - 1;
    let (status, _, _, body) = get_bytes(client.get(url).header("Range", format!("bytes={start}-{end}"))).await?;
    if status == 206 {
        return Ok(body);
    }
    let s = start as usize;
    body.get(s..(s + len as usize).min(body.len())).map(<[u8]>::to_vec).ok_or_else(|| "the pack is smaller than expected".to_string())
}

pub struct Pack {
    pub entries: Vec<Entry>,
    pub index: Value,
}

/// The file list and the index of a pack, without downloading the rest of it.
pub async fn read_pack(client: &reqwest::Client, url: &str) -> Result<Pack, String> {
    let (tail, total) = fetch_tail(client, url).await?;
    let tail_start = total.saturating_sub(tail.len() as u64);
    let eocd = parse_eocd(&tail)?;
    let cd = if eocd.cd_offset >= tail_start {
        let from = (eocd.cd_offset - tail_start) as usize;
        tail.get(from..from + eocd.cd_size as usize).ok_or("the file list of the zip is cut off")?.to_vec()
    } else {
        fetch_range(client, url, eocd.cd_offset, eocd.cd_size).await?
    };
    let entries = parse_central(&cd)?;
    let idx = entries.iter().find(|e| e.name == "modrinth.index.json").ok_or("this is not a Modrinth pack")?.clone();
    let data = if idx.offset >= tail_start {
        tail[(idx.offset - tail_start) as usize..].to_vec()
    } else {
        // local header, name and extra field, then the packed index
        fetch_range(client, url, idx.offset, 30 + idx.comp_size + 4096).await?
    };
    let index = serde_json::from_slice(&extract(&idx, &data)?).map_err(err)?;
    Ok(Pack { entries, index })
}

/// The download address of the pack file of a version.
fn pack_url(version: &Value) -> Option<String> {
    let files = version["files"].as_array()?;
    files
        .iter()
        .find(|f| f["primary"].as_bool() == Some(true))
        .or_else(|| files.iter().find(|f| f["filename"].as_str().is_some_and(|n| n.ends_with(".mrpack"))))
        .and_then(|f| f["url"].as_str().map(String::from))
}

/// `id -> value` for Modrinth projects or versions, 100 at a time. Missing ones stay out.
async fn names(client: &reqwest::Client, what: &str, field: &str, ids: Vec<String>) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for chunk in ids.chunks(100) {
        let Ok(list) = get_json(client, &format!("{API}/{what}"), &[("ids", json!(chunk).to_string())]).await else { continue };
        for item in list.as_array().into_iter().flatten() {
            if let (Some(id), Some(v)) = (item["id"].as_str(), item[field].as_str()) {
                out.insert(id.to_string(), v.to_string());
            }
        }
    }
    out
}

fn file_label(path: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    file.strip_suffix(".jar").or_else(|| file.strip_suffix(".zip")).unwrap_or(file).to_string()
}

fn limited(list: Vec<String>) -> Value {
    let more = list.len().saturating_sub(LIST_LIMIT);
    json!({ "items": list.into_iter().take(LIST_LIMIT).collect::<Vec<_>>(), "more": more })
}

/// The changes between two versions of a pack.
/// `current_id` is the installed version; `current_number` is used if the id is not known.
pub async fn changes(
    client: &reqwest::Client,
    project_id: &str,
    current_id: Option<&str>,
    current_number: &str,
    latest_number: &str,
) -> Result<Value, String> {
    let versions = get_json(client, &format!("{API}/project/{project_id}/version"), &[]).await?;
    let list = versions.as_array().ok_or("unexpected answer of Modrinth")?;
    let by_number = |n: &str| list.iter().find(|v| v["version_number"].as_str() == Some(n));
    let new_v = by_number(latest_number).ok_or("the new version of the pack was not found on Modrinth")?;
    let old_v = current_id
        .and_then(|id| list.iter().find(|v| v["id"].as_str() == Some(id)))
        .or_else(|| by_number(current_number))
        .ok_or("the installed version of the pack was not found on Modrinth")?;
    let (old_url, new_url) = (
        pack_url(old_v).ok_or("the installed version has no pack file")?,
        pack_url(new_v).ok_or("the new version has no pack file")?,
    );
    let (old_pack, new_pack) = (read_pack(client, &old_url).await?, read_pack(client, &new_url).await?);

    let mods = diff_mods(&pack_files(&old_pack.index), &pack_files(&new_pack.index));
    let files = diff_overrides(&old_pack.entries, &new_pack.entries);
    let game = diff_game(&old_pack.index, &new_pack.index);

    // readable names: project titles and version numbers (the file names are the fallback)
    let mut project_ids: Vec<String> = Vec::new();
    let mut version_ids: Vec<String> = Vec::new();
    for f in mods.added.iter().chain(&mods.removed).chain(mods.changed.iter().flat_map(|(a, b)| [a, b])) {
        project_ids.extend(f.project.clone());
        version_ids.extend(f.version.clone());
    }
    project_ids.sort();
    project_ids.dedup();
    version_ids.sort();
    version_ids.dedup();
    let titles = names(client, "projects", "title", project_ids).await;
    let numbers = names(client, "versions", "version_number", version_ids).await;
    let title = |f: &PackFile| f.project.as_ref().and_then(|p| titles.get(p)).cloned().unwrap_or_else(|| file_label(&f.path));
    let number = |f: &PackFile| f.version.as_ref().and_then(|v| numbers.get(v)).cloned().unwrap_or_else(|| file_label(&f.path));

    let sorted = |mut v: Vec<Value>| {
        v.sort_by_key(|x| x["name"].as_str().unwrap_or("").to_lowercase());
        v
    };
    let added = sorted(mods.added.iter().map(|f| json!({ "name": title(f), "version": number(f) })).collect());
    let removed = sorted(mods.removed.iter().map(|f| json!({ "name": title(f), "version": number(f) })).collect());
    let changed = sorted(mods.changed.iter().map(|(a, b)| json!({ "name": title(b), "from": number(a), "to": number(b) })).collect());

    Ok(json!({
        "from": old_v["version_number"], "to": new_v["version_number"],
        "game": game.iter().map(|(n, a, b)| json!({ "name": n, "from": a, "to": b })).collect::<Vec<_>>(),
        "mods": { "added": added, "changed": changed, "removed": removed },
        "files": {
            "added": limited(files.added), "changed": limited(files.changed), "removed": limited(files.removed),
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zip_with(files: &[(&str, &str, bool)]) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        let mut w = zip::ZipWriter::new(&mut buf);
        for (name, text, deflate) in files {
            let method = if *deflate { zip::CompressionMethod::Deflated } else { zip::CompressionMethod::Stored };
            w.start_file(*name, zip::write::SimpleFileOptions::default().compression_method(method)).unwrap();
            w.write_all(text.as_bytes()).unwrap();
        }
        w.finish().unwrap();
        buf.into_inner()
    }

    fn read_index(bytes: &[u8]) -> (Vec<Entry>, Value) {
        let eocd = parse_eocd(bytes).unwrap();
        let cd = &bytes[eocd.cd_offset as usize..(eocd.cd_offset + eocd.cd_size) as usize];
        let entries = parse_central(cd).unwrap();
        let idx = entries.iter().find(|e| e.name == "modrinth.index.json").unwrap().clone();
        let json = extract(&idx, &bytes[idx.offset as usize..]).unwrap();
        (entries, serde_json::from_slice(&json).unwrap())
    }

    #[test]
    fn reads_the_index_out_of_a_zip_packed_or_stored() {
        for deflate in [true, false] {
            let index = r#"{"files":[{"path":"mods/a.jar","hashes":{"sha1":"1"},"downloads":["https://cdn.modrinth.com/data/PROJ/versions/VER/a.jar"]}],"dependencies":{"minecraft":"1.20.1"}}"#;
            let zip = zip_with(&[("overrides/config/x.toml", "a=1", true), ("modrinth.index.json", index, deflate), ("overrides/options.txt", "fov:70", false)]);
            let (entries, json) = read_index(&zip);
            assert_eq!(entries.len(), 3);
            let files = pack_files(&json);
            assert_eq!(files.len(), 1);
            assert_eq!((files[0].project.as_deref(), files[0].version.as_deref()), (Some("PROJ"), Some("VER")));
        }
    }

    #[test]
    fn zip_errors_are_clear() {
        assert!(parse_eocd(b"not a zip at all").is_err());
        assert!(parse_central(&[0; 10]).is_err());
        let zip = zip_with(&[("modrinth.index.json", "{}", true)]);
        let (_, _) = read_index(&zip);
        let e = Entry { name: "x".into(), offset: 0, comp_size: 5, crc: 0, method: 99 };
        assert!(extract(&e, &zip).is_err());
        assert!(extract(&Entry { method: 0, ..e.clone() }, &[1, 2, 3]).is_err());
    }

    #[test]
    fn project_and_version_come_from_the_download_address() {
        assert_eq!(ids_from_url("https://cdn.modrinth.com/data/AANobbMI/versions/tFw0iWAk/sodium.jar"), (Some("AANobbMI".into()), Some("tFw0iWAk".into())));
        assert_eq!(ids_from_url("https://edge.forgecdn.net/files/1/2/foo.jar"), (None, None));
    }

    fn file(path: &str, sha1: &str, p: Option<&str>, v: Option<&str>) -> PackFile {
        PackFile { path: path.into(), sha1: sha1.into(), project: p.map(String::from), version: v.map(String::from) }
    }

    #[test]
    fn mods_added_changed_removed() {
        let old = [
            file("mods/sodium-0.5.jar", "a", Some("SOD"), Some("v1")),
            file("mods/lithium-1.jar", "b", Some("LIT"), Some("v1")),
            file("mods/gone.jar", "c", Some("GON"), Some("v1")),
            file("mods/curse-mod-1.0.jar", "d", None, None),
        ];
        let new = [
            file("mods/sodium-0.6.jar", "a2", Some("SOD"), Some("v2")),
            file("mods/lithium-1.jar", "b", Some("LIT"), Some("v1")),
            file("mods/fresh.jar", "e", Some("NEW"), Some("v1")),
            file("mods/curse-mod-1.1.jar", "d2", None, None),
        ];
        let d = diff_mods(&old, &new);
        assert_eq!(d.added.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["mods/fresh.jar"]);
        assert_eq!(d.removed.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["mods/gone.jar"]);
        let changed: Vec<_> = d.changed.iter().map(|(a, b)| (a.path.as_str(), b.path.as_str())).collect();
        assert_eq!(changed, [("mods/sodium-0.5.jar", "mods/sodium-0.6.jar"), ("mods/curse-mod-1.0.jar", "mods/curse-mod-1.1.jar")]);
        // the same pack twice: no changes
        assert_eq!(diff_mods(&new, &new), ModDiff::default());
    }

    #[test]
    fn loose_names_ignore_the_version() {
        assert_eq!(loose_key("mods/sodium-fabric-0.5.8+mc1.20.4.jar"), "mods/sodium-fabric");
        assert_eq!(loose_key("mods/Foo_v2.3.jar"), "mods/foo");
        assert_eq!(loose_key("mods/nonumber.jar"), "mods/nonumber");
        assert_eq!(loose_key("mods/a.jar.disabled"), "mods/a.jar");
    }

    #[test]
    fn overrides_compare_by_checksum() {
        let e = |name: &str, crc: u32| Entry { name: name.into(), offset: 0, comp_size: 0, crc, method: 0 };
        let old = [e("overrides/config/a.toml", 1), e("overrides/config/b.toml", 2), e("overrides/scripts/", 0), e("modrinth.index.json", 9), e("overrides/old.txt", 3)];
        let new = [e("overrides/config/a.toml", 1), e("overrides/config/b.toml", 5), e("overrides/new.txt", 4), e("overrides/other/", 0), e("modrinth.index.json", 10)];
        let d = diff_overrides(&old, &new);
        assert_eq!((d.added, d.changed, d.removed), (vec!["overrides/new.txt".to_string()], vec!["overrides/config/b.toml".to_string()], vec!["overrides/old.txt".to_string()]));
    }

    #[test]
    fn game_and_loader_versions() {
        let old = json!({ "dependencies": { "minecraft": "1.20.1", "fabric-loader": "0.14.0" } });
        let new = json!({ "dependencies": { "minecraft": "1.20.4", "fabric-loader": "0.14.0", "quilt-loader": "0.2" } });
        assert_eq!(diff_game(&old, &new), vec![("Minecraft".into(), "1.20.1".into(), "1.20.4".into()), ("Quilt".into(), "-".into(), "0.2".into())]);
        assert!(diff_game(&old, &old).is_empty());
    }

    #[test]
    fn picks_the_primary_pack_file() {
        let v = json!({ "files": [{ "url": "u1", "filename": "a.txt" }, { "url": "u2", "filename": "p.mrpack" }, { "url": "u3", "filename": "q.mrpack", "primary": true }] });
        assert_eq!(pack_url(&v).as_deref(), Some("u3"));
        let v = json!({ "files": [{ "url": "u1", "filename": "a.txt" }, { "url": "u2", "filename": "p.mrpack" }] });
        assert_eq!(pack_url(&v).as_deref(), Some("u2"));
        assert_eq!(pack_url(&json!({})), None);
    }

    #[test]
    fn long_lists_are_cut() {
        let l = limited((0..LIST_LIMIT + 5).map(|i| i.to_string()).collect());
        assert_eq!((l["items"].as_array().unwrap().len(), l["more"].as_u64()), (LIST_LIMIT, Some(5)));
    }
}
