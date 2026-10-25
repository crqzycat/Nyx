use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use tokio::process::Command;

use crate::download::{download_verified, DownloadTask};
use crate::paths::Dirs;
use crate::rules::Os;

fn exe_name() -> &'static str {
    if cfg!(windows) {
        "java.exe"
    } else {
        "java"
    }
}

/// `"21.0.1"` -> 21, `"1.8.0_392"` -> 8, `"25"` -> 25
fn parse_major(text: &str) -> Option<u32> {
    let start = text.find('"')? + 1;
    let rest = &text[start..];
    let end = rest.find('"')?;
    let mut parts = rest[..end].split(['.', '-', '+', '_']);
    let first = parts.next()?;
    if first == "1" {
        parts.next()?.parse().ok()
    } else {
        first.parse().ok()
    }
}

/// Major version of the Java at `path`, or `None` if it does not run.
pub async fn java_major(path: &Path) -> Option<u32> {
    let out = Command::new(path).arg("-version").output().await.ok()?;
    let mut text = String::from_utf8_lossy(&out.stderr).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stdout));
    parse_major(&text)
}

/// Looks one folder level at a time for `<dir>/bin/java`, up to `depth` levels deep.
fn find_java_exes(dir: &Path, depth: u32) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        let direct = p.join("bin").join(exe_name());
        let mac = p.join("Contents").join("Home").join("bin").join(exe_name());
        if direct.is_file() {
            out.push(direct);
        } else if mac.is_file() {
            out.push(mac);
        } else if depth > 1 {
            out.extend(find_java_exes(&p, depth - 1));
        }
    }
    out
}

fn system_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Ok(base) = std::env::var(var) {
                for sub in [
                    "Java",
                    "Eclipse Adoptium",
                    "Microsoft",
                    "Zulu",
                    "BellSoft",
                    "Amazon Corretto",
                    "Semeru",
                ] {
                    roots.push(PathBuf::from(&base).join(sub));
                }
            }
        }
        // Runtimes of the vanilla launcher
        if let Ok(appdata) = std::env::var("APPDATA") {
            roots.push(PathBuf::from(appdata).join(".minecraft").join("runtime"));
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            roots.push(
                PathBuf::from(local)
                    .join("Packages")
                    .join("Microsoft.4297127D64EC6_8wekyb3d8bbwe")
                    .join("LocalCache")
                    .join("Local")
                    .join("runtime"),
            );
        }
    } else {
        roots.push(PathBuf::from("/usr/lib/jvm"));
        roots.push(PathBuf::from("/Library/Java/JavaVirtualMachines"));
        if let Some(home) = std::env::var_os("HOME") {
            roots.push(PathBuf::from(home).join(".minecraft").join("runtime"));
        }
    }
    roots
}

fn candidates(dirs: &Dirs, major: u32) -> Vec<PathBuf> {
    let mut c = find_java_exes(&dirs.runtime(major), 2);
    if let Ok(home) = std::env::var("JAVA_HOME") {
        c.push(PathBuf::from(home).join("bin").join(exe_name()));
    }
    for root in system_roots() {
        c.extend(find_java_exes(&root, 4));
    }
    c.push(PathBuf::from(exe_name())); // from PATH
    c
}

/// Finds an installed Java with exactly the requested major version.
pub async fn find_java(dirs: &Dirs, major: u32) -> Option<PathBuf> {
    let mut seen = HashSet::new();
    for c in candidates(dirs, major) {
        if !seen.insert(c.clone()) {
            continue;
        }
        if java_major(&c).await == Some(major) {
            return Some(c);
        }
    }
    None
}

/// Uses an installed Java if there is one, otherwise downloads a Temurin JRE.
pub async fn ensure_java(
    client: &reqwest::Client,
    dirs: &Dirs,
    major: u32,
    os: &Os,
) -> Result<PathBuf> {
    if let Some(p) = find_java(dirs, major).await {
        return Ok(p);
    }
    download_java(client, dirs, major, os).await
}

async fn download_java(
    client: &reqwest::Client,
    dirs: &Dirs,
    major: u32,
    os: &Os,
) -> Result<PathBuf> {
    let api_os = match os.name {
        "osx" => "mac",
        other => other,
    };
    let api_arch = match os.arch {
        "x86_64" => "x64",
        "arm64" => "aarch64",
        "x86" => "x32",
        other => other,
    };
    let url = format!(
        "https://api.adoptium.net/v3/binary/latest/{major}/ga/{api_os}/{api_arch}/jre/hotspot/normal/eclipse"
    );
    let ext = if os.name == "windows" { "zip" } else { "tar.gz" };
    let archive = dirs.runtime_dir().join(format!("{major}.{ext}"));

    download_verified(client, &DownloadTask { url, dest: archive.clone(), sha1: None }).await?;

    let target = dirs.runtime(major);
    {
        let archive = archive.clone();
        let target = target.clone();
        tokio::task::spawn_blocking(move || extract_archive(&archive, &target)).await??;
    }
    let _ = tokio::fs::remove_file(&archive).await;

    find_java_exes(&target, 2)
        .into_iter()
        .next()
        .with_context(|| format!("no java executable found in {}", target.display()))
}

fn extract_archive(archive: &Path, target: &Path) -> Result<()> {
    std::fs::create_dir_all(target)?;
    let file = std::fs::File::open(archive)?;
    if archive.extension().is_some_and(|e| e == "zip") {
        zip::ZipArchive::new(file)?.extract(target)?;
    } else {
        tar::Archive::new(flate2::read::GzDecoder::new(file)).unpack(target)?;
    }
    Ok(())
}
