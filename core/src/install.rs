use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use anyhow::Result;
use serde::Deserialize;

use crate::download::{download_all, download_verified, DownloadTask};
use crate::paths::Dirs;
use crate::rules::{rules_allow, Os};
use crate::version::{Library, VersionJson};

const RESOURCES_URL: &str = "https://resources.download.minecraft.net";

#[derive(Deserialize)]
struct AssetIndex {
    objects: HashMap<String, AssetObject>,
}

#[derive(Deserialize)]
struct AssetObject {
    hash: String,
}

/// Everything the launch step needs after a successful install.
#[derive(Debug, Clone)]
pub struct Installed {
    pub client_jar: PathBuf,
    /// Library jars for the classpath (without the client jar).
    pub classpath: Vec<PathBuf>,
    /// Old-style native jars (pre 1.19) that still have to be extracted.
    pub native_jars: Vec<PathBuf>,
    pub asset_index_id: String,
}

struct LibFile {
    rel_path: String,
    url: String,
    sha1: Option<String>,
    native: bool,
}

/// `group:artifact:version[:classifier]` -> `group/artifact/version/artifact-version[-classifier].jar`
fn maven_path(name: &str) -> Option<String> {
    let name = name.split('@').next()?;
    let mut parts = name.split(':');
    let group = parts.next()?;
    let artifact = parts.next()?;
    let version = parts.next()?;
    let file = match parts.next() {
        Some(classifier) => format!("{artifact}-{version}-{classifier}.jar"),
        None => format!("{artifact}-{version}.jar"),
    };
    Some(format!("{}/{artifact}/{version}/{file}", group.replace('.', "/")))
}

fn library_files(lib: &Library, os: &Os) -> Vec<LibFile> {
    let mut out = Vec::new();
    let dl = lib.downloads.as_ref();

    if let Some(a) = dl.and_then(|d| d.artifact.as_ref()) {
        out.push(LibFile {
            rel_path: a.path.clone(),
            url: a.url.clone(),
            sha1: Some(a.sha1.clone()).filter(|s| !s.is_empty()),
            native: false,
        });
    } else if dl.is_none() {
        if let (Some(base), Some(path)) = (lib.url.as_ref(), maven_path(&lib.name)) {
            out.push(LibFile {
                url: format!("{}/{}", base.trim_end_matches('/'), path),
                rel_path: path,
                sha1: lib.sha1.clone(),
                native: false,
            });
        }
    }

    if let (Some(natives), Some(classifiers)) =
        (lib.natives.as_ref(), dl.and_then(|d| d.classifiers.as_ref()))
    {
        if let Some(key) = natives.get(os.name) {
            let bits = if os.arch == "x86" { "32" } else { "64" };
            let key = key.replace("${arch}", bits);
            if let Some(a) = classifiers.get(&key) {
                out.push(LibFile {
                    rel_path: a.path.clone(),
                    url: a.url.clone(),
                    sha1: Some(a.sha1.clone()).filter(|s| !s.is_empty()),
                    native: true,
                });
            }
        }
    }
    out
}

/// Downloads client jar, libraries and all assets of a version (skips files that are already valid).
pub async fn install_version(
    client: &reqwest::Client,
    dirs: &Dirs,
    v: &VersionJson,
    os: &Os,
    on_progress: impl FnMut(usize, usize),
) -> Result<Installed> {
    let features = HashMap::new();
    let mut tasks = Vec::new();
    let mut seen = HashSet::new();
    let mut classpath = Vec::new();
    let mut native_jars = Vec::new();

    let client_jar = dirs.client_jar(v.jar_id());
    seen.insert(client_jar.clone());
    tasks.push(DownloadTask {
        url: v.downloads.client.url.clone(),
        dest: client_jar.clone(),
        sha1: Some(v.downloads.client.sha1.clone()),
    });

    for lib in &v.libraries {
        if let Some(rules) = &lib.rules {
            if !rules_allow(rules, os, &features) {
                continue;
            }
        }
        let files = library_files(lib, os);
        if files.is_empty() {
            // Written by a loader installer: nothing to download, but it belongs on the classpath
            if let Some(path) = maven_path(&lib.name) {
                let dest = dirs.library(&path);
                if dest.exists() {
                    classpath.push(dest);
                }
            }
            continue;
        }
        for f in files {
            let dest = dirs.library(&f.rel_path);
            if f.native {
                native_jars.push(dest.clone());
            } else {
                classpath.push(dest.clone());
            }
            // an empty URL means the loader installer creates this file
            if !f.url.is_empty() && seen.insert(dest.clone()) {
                tasks.push(DownloadTask { url: f.url, dest, sha1: f.sha1 });
            }
        }
    }

    let index_path = dirs.asset_index_file(&v.asset_index.id);
    download_verified(
        client,
        &DownloadTask {
            url: v.asset_index.url.clone(),
            dest: index_path.clone(),
            sha1: Some(v.asset_index.sha1.clone()),
        },
    )
    .await?;
    let index: AssetIndex = serde_json::from_slice(&tokio::fs::read(&index_path).await?)?;
    for obj in index.objects.values() {
        let dest = dirs.asset_object(&obj.hash);
        if seen.insert(dest.clone()) {
            tasks.push(DownloadTask {
                url: format!("{RESOURCES_URL}/{}/{}", &obj.hash[..2], obj.hash),
                dest,
                sha1: Some(obj.hash.clone()),
            });
        }
    }

    download_all(client, tasks, 16, on_progress).await?;

    Ok(Installed {
        client_jar,
        classpath,
        native_jars,
        asset_index_id: v.asset_index.id.clone(),
    })
}
