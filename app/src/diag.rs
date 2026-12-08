//! Diagnostics package: a ZIP with the log, crash reports, Java, RAM and the mod list of one instance.
//! It never contains accounts, tokens or the launcher settings. Secrets that end up in a log
//! (access tokens, session IDs) are masked before they are written.

use serde_json::Value;
use std::io::Write;
use std::path::Path;

/// Newest crash reports that are included.
const MAX_CRASH_REPORTS: usize = 3;
/// Largest part of a single log that is included (the end of the file).
const MAX_LOG_BYTES: u64 = 512 * 1024;

/// Keys of the instance data that are never written, whatever they contain.
fn is_secret_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    ["token", "secret", "password", "passwd", "auth", "session", "xuid", "uuid", "cookie", "credential"]
        .iter()
        .any(|s| k.contains(s))
}

/// Removes secret-looking keys from a JSON value (recursively).
pub fn strip_secrets(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.iter()
                .filter(|(k, _)| !is_secret_key(k))
                .map(|(k, v)| (k.clone(), strip_secrets(v)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(strip_secrets).collect()),
        other => other.clone(),
    }
}

/// Masks the value after launch arguments that carry secrets, `token:` values and JWT-like strings.
pub fn redact(text: &str) -> String {
    const SECRET_FLAGS: [&str; 6] = ["--accesstoken", "--uuid", "--xuid", "--clientid", "--session", "--password"];
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let body = line.strip_suffix('\n').unwrap_or(line);
        let body = body.strip_suffix('\r').unwrap_or(body);
        let nl = &line[body.len()..];
        out.push_str(&redact_line(body, &SECRET_FLAGS));
        out.push_str(nl);
    }
    out
}

fn redact_line(line: &str, flags: &[&str]) -> String {
    // 1. "token:<value>" (old "Session ID is token:..." lines)
    let mut s = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(p) = rest.to_ascii_lowercase().find("token:") {
        let end = p + "token:".len();
        s.push_str(&rest[..end]);
        let tail = &rest[end..];
        let cut = tail.find(|c: char| c.is_whitespace() || c == ')' || c == ']' || c == '"').unwrap_or(tail.len());
        if cut > 0 {
            s.push_str("***");
        }
        rest = &tail[cut..];
    }
    s.push_str(rest);

    // 2. word by word: the value after a secret flag and anything that looks like a JWT
    let mut out = String::with_capacity(s.len());
    let mut mask_next = false;
    let mut first = true;
    for part in s.split(' ') {
        if !first {
            out.push(' ');
        }
        first = false;
        let bare = part.trim_matches(|c: char| c == '"' || c == '\'' || c == ',' || c == '[' || c == ']');
        if mask_next && !bare.is_empty() {
            out.push_str(&part.replacen(bare, "***", 1));
            mask_next = false;
            continue;
        }
        let low = bare.to_ascii_lowercase();
        if flags.iter().any(|f| low == *f) {
            mask_next = true;
            out.push_str(part);
        } else if let Some((k, _)) = bare.split_once('=').filter(|(k, _)| flags.iter().any(|f| k.eq_ignore_ascii_case(f))) {
            out.push_str(&part.replacen(bare, &format!("{k}=***"), 1));
        } else if bare.len() > 40 && bare.starts_with("eyJ") {
            out.push_str(&part.replacen(bare, "***", 1));
        } else {
            out.push_str(part);
        }
    }
    out
}

/// The last `max` bytes of a file as text (cut at a line start), `None` if it cannot be read.
fn read_tail(path: &Path, max: u64) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let start = len.saturating_sub(max);
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf).into_owned();
    if start > 0 {
        return Some(text.split_once('\n').map(|(_, r)| r.to_string()).unwrap_or_default());
    }
    Some(text)
}

fn human_size(n: u64) -> String {
    if n >= 1024 * 1024 {
        format!("{:.1} MB", n as f64 / (1024.0 * 1024.0))
    } else {
        format!("{} KB", n.div_ceil(1024))
    }
}

/// File names (no contents) of one folder, one per line with size. Empty list if the folder is missing.
fn listing(dir: &Path) -> Vec<String> {
    let mut rows: Vec<String> = match std::fs::read_dir(dir) {
        Ok(rd) => rd
            .flatten()
            .filter_map(|e| {
                let md = e.metadata().ok()?;
                if !md.is_file() {
                    return None;
                }
                Some(format!("{}\t{}", e.file_name().to_string_lossy(), human_size(md.len())))
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    rows.sort_by_key(|r| r.to_lowercase());
    rows
}

/// Everything from the game folder that goes into the package: `(name in the ZIP, content)`.
pub fn collect_game_files(game_dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();

    if let Some(log) = read_tail(&game_dir.join("logs").join("latest.log"), MAX_LOG_BYTES) {
        files.push(("latest.log".into(), redact(&log).into_bytes()));
    }

    // newest crash reports first
    let mut crashes: Vec<(std::time::SystemTime, std::path::PathBuf)> = std::fs::read_dir(game_dir.join("crash-reports"))
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "txt"))
                .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
                .collect()
        })
        .unwrap_or_default();
    crashes.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, p) in crashes.into_iter().take(MAX_CRASH_REPORTS) {
        if let Some(text) = read_tail(&p, MAX_LOG_BYTES / 2) {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "crash.txt".into());
            files.push((format!("crash-reports/{name}"), redact(&text).into_bytes()));
        }
    }

    // JVM crash logs sit in the game folder
    let mut hs: Vec<std::path::PathBuf> = std::fs::read_dir(game_dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("hs_err_pid")))
                .collect()
        })
        .unwrap_or_default();
    hs.sort();
    for p in hs.into_iter().rev().take(1) {
        if let Some(text) = read_tail(&p, MAX_LOG_BYTES / 2) {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            files.push((name, redact(&text).into_bytes()));
        }
    }

    let mut mods = String::new();
    for (folder, title) in [("mods", "Mods"), ("resourcepacks", "Resource packs"), ("shaderpacks", "Shader packs")] {
        let rows = listing(&game_dir.join(folder));
        if rows.is_empty() {
            continue;
        }
        mods.push_str(&format!("{title} ({}):\n", rows.len()));
        for r in rows {
            mods.push_str("  ");
            mods.push_str(&r);
            mods.push('\n');
        }
        mods.push('\n');
    }
    if mods.is_empty() {
        mods.push_str("No mods, resource packs or shader packs.\n");
    }
    files.push(("mods.txt".into(), mods.into_bytes()));
    files
}

/// Writes the ZIP. `info` becomes `info.txt`, `files` come as they are.
pub fn write_zip(target: &Path, info: &str, files: Vec<(String, Vec<u8>)>) -> Result<(), String> {
    let file = std::fs::File::create(target).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    zip.start_file("info.txt", opts).map_err(|e| e.to_string())?;
    zip.write_all(info.as_bytes()).map_err(|e| e.to_string())?;
    for (name, bytes) in files {
        zip.start_file(name, opts).map_err(|e| e.to_string())?;
        zip.write_all(&bytes).map_err(|e| e.to_string())?;
    }
    zip.finish().map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn masks_launch_arguments() {
        let r = redact("Launching: java --accessToken eyJabc.def --username Steve --uuid 1234-5678 --version 1.21");
        assert!(!r.contains("eyJabc"));
        assert!(!r.contains("1234-5678"));
        assert!(r.contains("--username Steve"));
        assert!(r.contains("--version 1.21"));
    }

    #[test]
    fn masks_session_token() {
        let r = redact("Minecraft (Session ID is token:abcDEF123:uuid-1) ok\nnext");
        assert!(!r.contains("abcDEF123"));
        assert!(r.contains("token:***"));
        assert!(r.ends_with("next"));
    }

    #[test]
    fn masks_equals_form_and_jwt() {
        let long = format!("eyJ{}", "a".repeat(60));
        let r = redact(&format!("x --accessToken=secret y {long}"));
        assert!(!r.contains("secret"));
        assert!(!r.contains(&long));
    }

    #[test]
    fn keeps_normal_lines_and_endings() {
        let t = "[12:00:00] [main/INFO]: Loading 12 mods\r\n[12:00:01] done\n";
        assert_eq!(redact(t), t);
    }

    #[test]
    fn strips_secret_keys() {
        let v = json!({"name": "a", "access_token": "x", "nested": {"Session": 1, "ok": 2}, "list": [{"uuid": "u", "v": 1}]});
        let s = strip_secrets(&v);
        assert_eq!(s, json!({"name": "a", "nested": {"ok": 2}, "list": [{"v": 1}]}));
    }

    #[test]
    fn builds_zip() {
        let dir = std::env::temp_dir().join(format!("nyx-diag-test-{}", std::process::id()));
        let game = dir.join("game");
        std::fs::create_dir_all(game.join("logs")).unwrap();
        std::fs::create_dir_all(game.join("mods")).unwrap();
        std::fs::write(game.join("logs/latest.log"), "hello --accessToken SECRET\nworld\n").unwrap();
        std::fs::write(game.join("mods/a.jar"), vec![0u8; 2048]).unwrap();
        std::fs::write(game.join("mods/b.jar.disabled"), b"x").unwrap();
        let files = collect_game_files(&game);
        let out = dir.join("out.zip");
        write_zip(&out, "info", files).unwrap();
        let mut z = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
        let names: Vec<String> = (0..z.len())
            .map(|i| z.by_index(i).unwrap().name().unwrap().into_owned())
            .collect();
        assert!(names.contains(&"info.txt".to_string()));
        assert!(names.contains(&"latest.log".to_string()));
        assert!(names.contains(&"mods.txt".to_string()));
        let mut log = String::new();
        std::io::Read::read_to_string(&mut z.by_name("latest.log").unwrap(), &mut log).unwrap();
        assert!(!log.contains("SECRET"));
        let mut m = String::new();
        std::io::Read::read_to_string(&mut z.by_name("mods.txt").unwrap(), &mut m).unwrap();
        assert!(m.contains("a.jar") && m.contains("b.jar.disabled"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
