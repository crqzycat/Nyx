use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::install::Installed;
use crate::paths::Dirs;
use crate::rules::{rules_allow, Os};
use crate::version::{Argument, OneOrMany, VersionJson};

pub struct LaunchOptions {
    pub java: PathBuf,
    pub game_dir: PathBuf,
    pub player_name: String,
    pub uuid: String,
    pub access_token: String,
    pub user_type: String,
    pub min_mem_mb: u32,
    pub max_mem_mb: u32,
    pub extra_jvm_args: Vec<String>,
    /// Appended to the game arguments, e.g. `--quickPlaySingleplayer <world>`
    pub extra_game_args: Vec<String>,
}

impl LaunchOptions {
    pub fn offline(java: PathBuf, game_dir: PathBuf, player_name: &str) -> Self {
        Self {
            java,
            game_dir,
            player_name: player_name.to_string(),
            uuid: offline_uuid(player_name),
            access_token: "0".to_string(),
            user_type: "legacy".to_string(),
            min_mem_mb: 512,
            max_mem_mb: 2048,
            extra_jvm_args: Vec::new(),
            extra_game_args: Vec::new(),
        }
    }
}

pub struct LaunchCommand {
    pub java: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
}

/// Same UUID a vanilla server in offline mode gives this name (UUID v3 of `OfflinePlayer:<name>`).
pub fn offline_uuid(name: &str) -> String {
    use md5::{Digest, Md5};
    let mut h: [u8; 16] = Md5::digest(format!("OfflinePlayer:{name}").as_bytes()).into();
    h[6] = (h[6] & 0x0f) | 0x30;
    h[8] = (h[8] & 0x3f) | 0x80;
    let s = hex::encode(h);
    format!("{}-{}-{}-{}-{}", &s[0..8], &s[8..12], &s[12..16], &s[16..20], &s[20..32])
}

fn expand(arg: &str, vars: &HashMap<&str, String>) -> String {
    let mut out = arg.to_string();
    for (key, value) in vars {
        out = out.replace(&format!("${{{key}}}"), value);
    }
    out
}

fn collect_args(
    args: &[Argument],
    os: &Os,
    features: &HashMap<String, bool>,
    vars: &HashMap<&str, String>,
) -> Vec<String> {
    let mut out = Vec::new();
    for arg in args {
        match arg {
            Argument::Plain(s) => out.push(expand(s, vars)),
            Argument::Conditional { rules, value } => {
                if !rules_allow(rules, os, features) {
                    continue;
                }
                match value {
                    OneOrMany::One(s) => out.push(expand(s, vars)),
                    OneOrMany::Many(list) => out.extend(list.iter().map(|s| expand(s, vars))),
                }
            }
        }
    }
    out
}

/// Extracts old-style native jars (pre 1.19) into `dir`.
fn extract_natives(jars: &[PathBuf], dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    for jar in jars {
        let mut archive = zip::ZipArchive::new(std::fs::File::open(jar)?)
            .with_context(|| format!("opening {}", jar.display()))?;
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i)?;
            if entry.is_dir() {
                continue;
            }
            let Some(name) = entry.enclosed_name() else {
                continue;
            };
            if name.starts_with("META-INF") {
                continue;
            }
            let out = dir.join(&name);
            if out.metadata().map(|m| m.len() == entry.size()).unwrap_or(false) {
                continue;
            }
            if let Some(parent) = out.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut file = std::fs::File::create(out)?;
            std::io::copy(&mut entry, &mut file)?;
        }
    }
    Ok(())
}

/// Builds the full Java command line for a version that was installed with `install_version`.
pub async fn prepare_launch(
    v: &VersionJson,
    installed: &Installed,
    dirs: &Dirs,
    opts: &LaunchOptions,
    os: &Os,
) -> Result<LaunchCommand> {
    tokio::fs::create_dir_all(&opts.game_dir).await?;

    let natives_dir = dirs.natives(&v.id);
    if !installed.native_jars.is_empty() {
        let jars = installed.native_jars.clone();
        let dir = natives_dir.clone();
        tokio::task::spawn_blocking(move || extract_natives(&jars, &dir)).await??;
    }

    // Classpath: libraries (deduplicated, order kept) + client jar
    let mut seen = HashSet::new();
    let mut entries: Vec<PathBuf> = Vec::new();
    for p in installed.classpath.iter().chain(std::iter::once(&installed.client_jar)) {
        if seen.insert(p.clone()) {
            entries.push(p.clone());
        }
    }
    let classpath = std::env::join_paths(&entries)?.to_string_lossy().into_owned();

    let token = &opts.access_token;
    let vars: HashMap<&str, String> = HashMap::from([
        ("auth_player_name", opts.player_name.clone()),
        ("auth_uuid", opts.uuid.clone()),
        ("auth_access_token", token.clone()),
        ("auth_session", format!("token:{token}:{}", opts.uuid)),
        ("auth_xuid", String::new()),
        ("clientid", String::new()),
        ("user_type", opts.user_type.clone()),
        ("user_properties", "{}".to_string()),
        ("version_name", v.id.clone()),
        ("version_type", v.kind.clone()),
        ("game_directory", opts.game_dir.to_string_lossy().into_owned()),
        ("assets_root", dirs.assets_root().to_string_lossy().into_owned()),
        ("game_assets", dirs.assets_root().to_string_lossy().into_owned()),
        ("assets_index_name", installed.asset_index_id.clone()),
        ("natives_directory", natives_dir.to_string_lossy().into_owned()),
        ("library_directory", dirs.libraries_root().to_string_lossy().into_owned()),
        ("classpath_separator", if cfg!(windows) { ";" } else { ":" }.to_string()),
        ("classpath", classpath),
        ("launcher_name", "Nyx".to_string()),
        ("launcher_version", env!("CARGO_PKG_VERSION").to_string()),
    ]);
    let features: HashMap<String, bool> = HashMap::new();

    let (jvm_args, game_args) = match (&v.arguments, &v.minecraft_arguments) {
        (Some(a), _) => (
            collect_args(&a.jvm, os, &features, &vars),
            collect_args(&a.game, os, &features, &vars),
        ),
        (None, Some(legacy)) => (
            vec![
                expand("-Djava.library.path=${natives_directory}", &vars),
                "-cp".to_string(),
                expand("${classpath}", &vars),
            ],
            legacy.split_whitespace().map(|s| expand(s, &vars)).collect(),
        ),
        (None, None) => anyhow::bail!("version {} has no launch arguments", v.id),
    };

    let mut args = vec![
        format!("-Xms{}M", opts.min_mem_mb),
        format!("-Xmx{}M", opts.max_mem_mb),
    ];
    args.extend(opts.extra_jvm_args.iter().cloned());
    args.extend(jvm_args);
    args.push(v.main_class.clone());
    args.extend(game_args);
    args.extend(opts.extra_game_args.iter().cloned());

    Ok(LaunchCommand {
        java: opts.java.clone(),
        args,
        cwd: opts.game_dir.clone(),
    })
}

/// Starts the game. On Windows no console window is created (closing it would kill the game) and the
/// output is discarded; Minecraft writes its own `logs/latest.log`. Elsewhere the output goes to the
/// parent's terminal.
pub fn spawn_game(cmd: &LaunchCommand) -> Result<tokio::process::Child> {
    let mut c = tokio::process::Command::new(&cmd.java);
    c.args(&cmd.args).current_dir(&cmd.cwd);
    #[cfg(windows)]
    {
        c.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    Ok(c.spawn()?)
}

impl LaunchOptions {
    /// Options for a logged-in Microsoft account.
    pub fn online(java: PathBuf, game_dir: PathBuf, account: &crate::auth::Account) -> Self {
        Self {
            java,
            game_dir,
            player_name: account.name.clone(),
            uuid: account.uuid.clone(),
            access_token: account.mc_access_token.clone(),
            user_type: "msa".to_string(),
            min_mem_mb: 512,
            max_mem_mb: 2048,
            extra_jvm_args: Vec::new(),
            extra_game_args: Vec::new(),
        }
    }
}