//! World backups of a local server: a zip with the world folders, the list of backups, keeping only the
//! last N automatic ones and putting a backup back.
//!
//! Only folders and files are handled here. Saving a running server first (`save-off`, `save-all flush`)
//! and the schedule are the job of servers.rs.

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Labels of backups the launcher makes on its own. Only these are removed when there are more than N:
/// a backup you made by hand ("manual") or before a restore ("safety") stays until you delete it.
const AUTO_LABELS: [&str; 2] = ["auto", "restart"];

/// A level name from server.properties as a folder name. A name that could leave the server folder is not used.
pub fn safe_level(name: &str) -> String {
    let n = name.trim();
    if n.is_empty() || n == "." || n.contains("..") || n.contains('/') || n.contains('\\') || n.contains(':') {
        "world".to_string()
    } else {
        n.to_string()
    }
}

/// The world folders that exist: the level and, for Paper and its relatives, the nether and the end.
pub fn world_dirs(data: &Path, level: &str) -> Vec<String> {
    [level.to_string(), format!("{level}_nether"), format!("{level}_the_end")]
        .into_iter()
        .filter(|d| data.join(d).is_dir())
        .collect()
}

/// `(year, month, day, hour, minute, second)` in UTC for seconds since 1970.
pub fn utc(epoch: u64) -> (i64, u32, u32, u32, u32, u32) {
    let days = (epoch / 86_400) as i64;
    let secs = epoch % 86_400;
    // civil date from the day count (Howard Hinnant's algorithm)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d, (secs / 3600) as u32, (secs % 3600 / 60) as u32, (secs % 60) as u32)
}

fn stamp(epoch: u64) -> String {
    let (y, mo, d, h, mi, s) = utc(epoch);
    format!("{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}")
}

/// A name the UI may ask for: letters, digits, `.`, `_`, `-` and the end `.zip`. Never a path.
pub fn valid_name(name: &str) -> bool {
    name.ends_with(".zip")
        && name.len() > 4
        && !name.contains("..")
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// The label of a backup file (`world-20260101-120000-auto.zip` -> `auto`).
fn label_of(name: &str) -> &str {
    name.strip_suffix(".zip").and_then(|n| n.rsplit_once('-')).map(|(_, l)| l).unwrap_or("")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backup {
    pub name: String,
    pub size: u64,
    /// Seconds since 1970 (when the file was written)
    pub time: u64,
    pub label: String,
}

impl Backup {
    pub fn to_json(&self) -> Value {
        json!({ "name": self.name, "size": self.size, "time": self.time, "label": self.label })
    }
}

/// Every file below `dir`, as paths inside `dir`. Symlinks and the lock file of the world are left out.
fn walk(dir: &Path, rel: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir.join(rel)) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let Ok(t) = e.file_type() else { continue };
        let path = rel.join(e.file_name());
        if t.is_symlink() {
            continue;
        } else if t.is_dir() {
            walk(dir, &path, out);
        } else if e.file_name() != "session.lock" {
            out.push(path);
        }
    }
}

fn slash(p: &Path) -> String {
    p.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/")
}

/// Packs the world folders into `backups/<level>-<date>-<label>.zip`. The file is written under another name
/// and renamed at the end, so a backup that was cut off never looks like a good one.
pub fn create(data: &Path, backups: &Path, level: &str, label: &str, now: u64) -> Result<Backup, String> {
    let dirs = world_dirs(data, level);
    if dirs.is_empty() {
        return Err(format!("There is no world folder \"{level}\" yet. Start the server once to create the world."));
    }
    std::fs::create_dir_all(backups).map_err(|e| format!("{}: {e}", backups.display()))?;
    let name = format!("{level}-{}-{label}.zip", stamp(now));
    if !valid_name(&name) {
        return Err("The world name has characters that cannot be used in a file name".into());
    }
    let part = backups.join(format!("{name}.part"));
    let result = (|| -> Result<(), String> {
        let file = std::fs::File::create(&part).map_err(|e| format!("{}: {e}", part.display()))?;
        let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
        let base = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).compression_level(Some(1));
        let mut buf = vec![0u8; 256 * 1024];
        for world in &dirs {
            zip.add_directory(format!("{world}/"), base).map_err(|e| e.to_string())?;
            let mut files = Vec::new();
            walk(&data.join(world), Path::new(""), &mut files);
            for rel in files {
                let src = data.join(world).join(&rel);
                let Ok(mut f) = std::fs::File::open(&src) else { continue };
                let len = f.metadata().map(|m| m.len()).unwrap_or(0);
                zip.start_file(format!("{world}/{}", slash(&rel)), base.large_file(len >= 0xFFFF_FFFF)).map_err(|e| e.to_string())?;
                loop {
                    let n = f.read(&mut buf).map_err(|e| format!("{}: {e}", src.display()))?;
                    if n == 0 {
                        break;
                    }
                    zip.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                }
            }
        }
        zip.finish().map_err(|e| e.to_string())?;
        Ok(())
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    let target = backups.join(&name);
    std::fs::rename(&part, &target).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        e.to_string()
    })?;
    let size = std::fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
    Ok(Backup { name, size, time: now, label: label.to_string() })
}

/// The backups, newest first.
pub fn list(backups: &Path) -> Vec<Backup> {
    let Ok(rd) = std::fs::read_dir(backups) else { return Vec::new() };
    let mut out: Vec<Backup> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if !valid_name(&name) {
                return None;
            }
            let md = e.metadata().ok()?;
            let time = md.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
            Some(Backup { label: label_of(&name).to_string(), name, size: md.len(), time })
        })
        .collect();
    out.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| b.name.cmp(&a.name)));
    out
}

/// Removes the oldest automatic backups so that `keep` of them are left. Returns how many were removed.
pub fn prune(backups: &Path, keep: usize) -> usize {
    let old: Vec<Backup> = list(backups).into_iter().filter(|b| AUTO_LABELS.contains(&b.label.as_str())).skip(keep.max(1)).collect();
    old.iter().filter(|b| std::fs::remove_file(backups.join(&b.name)).is_ok()).count()
}

pub fn delete(backups: &Path, name: &str) -> Result<(), String> {
    if !valid_name(name) {
        return Err("Unknown backup".into());
    }
    std::fs::remove_file(backups.join(name)).map_err(|e| format!("{name}: {e}"))
}

/// Puts the worlds of a backup back into the server folder. The worlds that are there now are replaced; they are
/// only deleted after the new ones are in place, and put back if something goes wrong.
/// The server must be stopped.
pub fn restore(data: &Path, backups: &Path, name: &str) -> Result<Vec<String>, String> {
    if !valid_name(name) {
        return Err("Unknown backup".into());
    }
    let file = std::fs::File::open(backups.join(name)).map_err(|_| "This backup does not exist any more".to_string())?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(|e| format!("This backup is damaged: {e}"))?;
    let tmp = data.join(".nyx-restore");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let unpack = (|| -> Result<Vec<String>, String> {
        let mut tops: Vec<String> = Vec::new();
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).map_err(|e| format!("This backup is damaged: {e}"))?;
            let Some(rel) = f.enclosed_name() else { return Err("This backup contains an unsafe path".into()) };
            let Some(top) = rel.components().next().map(|c| c.as_os_str().to_string_lossy().into_owned()) else { continue };
            if !tops.contains(&top) {
                tops.push(top);
            }
            let out = tmp.join(&rel);
            if f.is_dir() {
                std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            } else {
                if let Some(parent) = out.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                let mut w = std::fs::File::create(&out).map_err(|e| format!("{}: {e}", out.display()))?;
                std::io::copy(&mut f, &mut w).map_err(|e| format!("{}: {e}", out.display()))?;
            }
        }
        if tops.is_empty() {
            return Err("This backup is empty".into());
        }
        Ok(tops)
    })();
    let tops = match unpack {
        Ok(t) => t,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&tmp);
            return Err(e);
        }
    };
    // swap: the world now -> .nyx-old-<name>, the unpacked world -> <name>
    let mut swapped: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    for top in &tops {
        let live = data.join(top);
        let old = data.join(format!(".nyx-old-{top}"));
        let _ = std::fs::remove_dir_all(&old);
        let had = live.exists();
        let step = (|| -> std::io::Result<()> {
            if had {
                std::fs::rename(&live, &old)?;
            }
            std::fs::rename(tmp.join(top), &live)
        })();
        match step {
            Ok(()) => swapped.push((live, had.then_some(old))),
            Err(e) => {
                if had && !live.exists() {
                    let _ = std::fs::rename(&old, &live);
                }
                for (live, old) in swapped.into_iter().rev() {
                    let _ = std::fs::remove_dir_all(&live);
                    if let Some(old) = old {
                        let _ = std::fs::rename(old, live);
                    }
                }
                let _ = std::fs::remove_dir_all(&tmp);
                return Err(format!("Could not put the world back: {e}"));
            }
        }
    }
    for (_, old) in swapped {
        if let Some(old) = old {
            let _ = std::fs::remove_dir_all(old);
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(tops)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nyx-srvbackup-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn put(base: &Path, rel: &str, text: &str) {
        let p = base.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    #[test]
    fn dates_in_utc() {
        assert_eq!(stamp(0), "19700101-000000");
        assert_eq!(stamp(1_700_000_000), "20231114-221320");
        assert_eq!(stamp(1_709_164_800), "20240229-000000"); // a leap day
        assert_eq!(utc(951_782_400).0, 2000);
    }

    #[test]
    fn names_and_levels_are_safe() {
        assert!(valid_name("world-20260101-120000-auto.zip"));
        for bad in ["../x.zip", "a/b.zip", "a\\b.zip", "x.txt", ".zip", "a b.zip", "x..zip"] {
            assert!(!valid_name(bad), "{bad}");
        }
        assert_eq!(safe_level("survival"), "survival");
        for bad in ["", "..", "../etc", "a/b", "a\\b", "C:x", "."] {
            assert_eq!(safe_level(bad), "world", "{bad}");
        }
        assert_eq!(label_of("world-20260101-120000-auto.zip"), "auto");
    }

    #[test]
    fn backs_up_the_three_dimensions_without_the_lock() {
        let data = tmp("b-data");
        let backups = tmp("b-out");
        put(&data, "world/level.dat", "L");
        put(&data, "world/region/r.0.0.mca", "R");
        put(&data, "world/session.lock", "x");
        put(&data, "world_nether/DIM-1/region/r.0.0.mca", "N");
        put(&data, "world_the_end/level.dat", "E");
        put(&data, "plugins/a.jar", "no");
        let b = create(&data, &backups, "world", "manual", 1_700_000_000).unwrap();
        assert_eq!(b.name, "world-20231114-221320-manual.zip");
        let mut z = zip::ZipArchive::new(std::fs::File::open(backups.join(&b.name)).unwrap()).unwrap();
        let names: Vec<String> = (0..z.len())
            .map(|i| z.by_index(i).unwrap().name().unwrap().into_owned())
            .collect();
        assert!(names.contains(&"world/region/r.0.0.mca".to_string()));
        assert!(names.contains(&"world_nether/DIM-1/region/r.0.0.mca".to_string()));
        assert!(names.contains(&"world_the_end/level.dat".to_string()));
        assert!(!names.iter().any(|n| n.contains("session.lock") || n.contains("plugins")));
        assert!(!backups.join(format!("{}.part", b.name)).exists());
        assert!(create(&data, &backups, "missing", "manual", 5).is_err());
    }

    #[test]
    fn keeps_the_last_n_automatic_backups_only() {
        let backups = tmp("p-out");
        let data = tmp("p-data");
        put(&data, "world/level.dat", "L");
        for (i, label) in ["auto", "auto", "restart", "manual", "auto", "safety", "auto"].iter().enumerate() {
            let b = create(&data, &backups, "world", label, 1_700_000_000 + i as u64 * 60).unwrap();
            // the file time is what orders them: set it explicitly
            let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000 + i as u64 * 60);
            std::fs::File::options().write(true).open(backups.join(&b.name)).unwrap().set_modified(t).unwrap();
        }
        assert_eq!(prune(&backups, 3), 2);
        let left: Vec<String> = list(&backups).into_iter().map(|b| b.label).collect();
        // newest first: auto, safety, auto, manual, restart (the two oldest autos are gone)
        assert_eq!(left, ["auto", "safety", "auto", "manual", "restart"]);
        assert_eq!(prune(&backups, 3), 0);
        delete(&backups, &list(&backups)[0].name).unwrap();
        assert!(delete(&backups, "../x.zip").is_err());
    }

    #[test]
    fn restore_replaces_the_world_and_keeps_the_rest() {
        let data = tmp("r-data");
        let backups = tmp("r-out");
        put(&data, "world/level.dat", "before");
        put(&data, "world/region/a.mca", "a");
        put(&data, "world_nether/level.dat", "nether-before");
        put(&data, "server.properties", "keep");
        let b = create(&data, &backups, "world", "manual", 1_700_000_000).unwrap();
        // the world changes after the backup
        put(&data, "world/level.dat", "after");
        put(&data, "world/new-file.txt", "new");
        std::fs::remove_dir_all(data.join("world_nether")).unwrap();
        let tops = restore(&data, &backups, &b.name).unwrap();
        assert_eq!(tops, ["world", "world_nether"]);
        assert_eq!(std::fs::read_to_string(data.join("world/level.dat")).unwrap(), "before");
        assert!(!data.join("world/new-file.txt").exists());
        assert_eq!(std::fs::read_to_string(data.join("world_nether/level.dat")).unwrap(), "nether-before");
        assert_eq!(std::fs::read_to_string(data.join("server.properties")).unwrap(), "keep");
        // nothing is left over
        let rest: Vec<String> = std::fs::read_dir(&data).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert!(!rest.iter().any(|n| n.starts_with(".nyx-")), "{rest:?}");
    }

    #[test]
    fn restore_refuses_bad_names_and_unsafe_zips() {
        let data = tmp("u-data");
        let backups = tmp("u-out");
        assert!(restore(&data, &backups, "../x.zip").is_err());
        assert!(restore(&data, &backups, "missing-1-auto.zip").is_err());
        // a zip with a path that leaves the folder
        let evil = backups.join("evil-1-auto.zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&evil).unwrap());
        z.start_file("../outside.txt", zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b"x").unwrap();
        z.finish().unwrap();
        put(&data, "world/level.dat", "keep");
        assert!(restore(&data, &backups, "evil-1-auto.zip").is_err());
        assert_eq!(std::fs::read_to_string(data.join("world/level.dat")).unwrap(), "keep");
        assert!(!data.parent().unwrap().join("outside.txt").exists());
        assert!(!data.join(".nyx-restore").exists());
    }
}
