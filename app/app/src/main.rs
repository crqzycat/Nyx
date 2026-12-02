#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bedrock;
mod diag;
mod modprofiles;
mod packdiff;
mod serverbackup;
mod servers;
mod syncx;
mod ui_settings;

use nyx_core::{
    accounts::{self, Identity, Store},
    http_client,
    launchers,
    instance::{launch_instance, Auth, Instance, Loader},
    files::{self, FileEntry, WorldInfo},
    loaders,
    manifest::fetch_manifest_cached,
    modpack,
    modrinth::{self, SearchHit},
    mods::{self, InstalledMod, Kind, ModEntry, UpdateInfo, VersionInfo},
    paths::Dirs,
    settings::Settings,
    skins,
};
use serde_json::json;
use servers::Servers;
use std::sync::Arc;
use std::collections::{HashMap, HashSet};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::oneshot;

struct AppState {
    dirs: Dirs,
    client: reqwest::Client,
    /// Only one mod operation at a time, they all write `mods.json`.
    mods_lock: tokio::sync::Mutex<()>,
    /// Running games by instance id. Sending on the channel kills the game.
    running: tokio::sync::Mutex<HashMap<String, oneshot::Sender<()>>>,
    /// Instances that are starting or running (at most one game per instance).
    active: tokio::sync::Mutex<HashSet<String>>,
    /// Downloads for several starting instances must not run at the same time (shared files).
    install_lock: tokio::sync::Mutex<()>,
}

/// Launcher settings, themes and statistics live in the app's config folder (not in the game data folder).
struct UiState {
    paths: ui_settings::Paths,
    /// Settings, themes and backups are written one at a time.
    write_lock: std::sync::Mutex<()>,
}

/// Sets environment variables for the game and restores the old values when dropped.
/// The game inherits them when it is started; launches are serialized by `install_lock`.
struct EnvGuard(Vec<(String, Option<std::ffi::OsString>)>);

#[allow(unused_unsafe)]
impl EnvGuard {
    fn set(vars: &[(String, String)]) -> Self {
        let mut saved = Vec::new();
        for (k, v) in vars {
            saved.push((k.clone(), std::env::var_os(k)));
            // names and values were validated in `ui_settings::launch_options`
            unsafe { std::env::set_var(k, v) };
        }
        EnvGuard(saved)
    }
}

#[allow(unused_unsafe)]
impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (k, old) in self.0.drain(..).rev() {
            unsafe {
                match old {
                    Some(v) => std::env::set_var(&k, v),
                    None => std::env::remove_var(&k),
                }
            }
        }
    }
}

/// Opens a folder or an address with the system default (`explorer` on Windows, `open` on macOS,
/// `xdg-open` on Linux). Returns a readable error when no opener is available.
fn open_with_system(target: &std::ffi::OsStr) -> Result<(), String> {
    let opener = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut c = std::process::Command::new(opener);
    c.arg(target)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    match c.spawn() {
        Ok(mut child) => {
            // reap the child in the background so no zombie stays behind
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(format!("Could not open it: \"{opener}\" is not installed"))
        }
        Err(e) => Err(e.to_string()),
    }
}

/// Runs a pre- or post-launch command in the game folder (`cmd /C` on Windows, `sh -c` elsewhere).
async fn run_hook(
    cmd: &str,
    dir: &std::path::Path,
    launch: &ui_settings::LaunchOptions,
    id: &str,
    name: &str,
    mc_version: &str,
) -> Result<(), String> {
    use std::process::Stdio;
    let _ = std::fs::create_dir_all(dir);
    #[cfg(windows)]
    let std_cmd = {
        use std::os::windows::process::CommandExt;
        let mut c = std::process::Command::new("cmd");
        c.arg("/C").raw_arg(cmd);
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        c
    };
    #[cfg(not(windows))]
    let std_cmd = {
        let mut c = std::process::Command::new("sh");
        c.arg("-c").arg(cmd);
        c
    };
    let mut c = tokio::process::Command::from(std_cmd);
    c.current_dir(dir)
        .env("NYX_INSTANCE_ID", id)
        .env("NYX_INSTANCE_NAME", name)
        .env("NYX_MC_VERSION", mc_version)
        .env("NYX_GAME_DIR", dir)
        .envs(launch.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let status = tokio::time::timeout(std::time::Duration::from_secs(120), c.status())
        .await
        .map_err(|_| "it did not finish within 2 minutes".to_string())?
        .map_err(err)?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("it exited with code {}", status.code().map_or("?".to_string(), |c| c.to_string())))
    }
}

fn err(e: impl std::fmt::Display) -> String {
    let msg = format!("{e:#}");
    if msg.contains("error sending request") || msg.contains("dns error") {
        format!("{msg}\nNo internet connection?")
    } else {
        msg
    }
}

/// The Azure client ID from the settings, or from the `NYX_CLIENT_ID` environment variable.
async fn client_id(dirs: &Dirs) -> Result<String, String> {
    // 1. a custom ID from the settings (advanced), 2. the ID built into this release, 3. the environment
    if let Some(id) = Settings::load(dirs).await.client_id.filter(|id| !id.trim().is_empty()) {
        return Ok(id);
    }
    if let Some(id) = nyx_core::config::built_in_client_id() {
        return Ok(id.to_string());
    }
    std::env::var("NYX_CLIENT_ID").map_err(|_| {
        "This build has no Microsoft client ID. Developers: set CLIENT_ID in core/src/config.rs or enter one under Settings > General > Advanced.".to_string()
    })
}

#[tauri::command]
async fn list_instances(state: State<'_, AppState>) -> Result<Vec<Instance>, String> {
    Instance::list(&state.dirs).await.map_err(err)
}

#[tauri::command]
async fn create_instance(
    state: State<'_, AppState>,
    name: String,
    mc_version: String,
    loader: String,
) -> Result<Instance, String> {
    let loader = Loader::parse(&loader);
    if let Some(supported) = loaders::supported_game_versions(&state.client, loader).await.map_err(err)? {
        if !supported.contains(&mc_version) {
            return Err(format!("{} does not support Minecraft {mc_version}", loader.label()));
        }
    }
    let inst = Instance::create(&state.dirs, name.trim(), &mc_version, loader).await.map_err(err)?;
    if Settings::load(&state.dirs).await.nyx_mod_auto_add {
        // a failure here must not block the new instance; the settings page can add the mod later
        if let Err(e) = nyx_core::nyx_mod::install_into(&state.client, &state.dirs, &inst).await {
            eprintln!("Nyx-Mod could not be added to {}: {e:#}", inst.name);
        }
    }
    Ok(inst)
}

#[tauri::command]
async fn delete_instance(state: State<'_, AppState>, id: String) -> Result<(), String> {
    if state.active.lock().await.contains(&id) {
        return Err("Stop the instance before deleting it".into());
    }
    Instance::delete(&state.dirs, &id).await.map_err(err)
}

#[tauri::command]
async fn release_versions(
    state: State<'_, AppState>,
    loader: String,
) -> Result<Vec<String>, String> {
    let manifest = fetch_manifest_cached(&state.client, &state.dirs).await.map_err(err)?;
    // Only offer versions the loader actually supports
    let supported = loaders::supported_game_versions(&state.client, Loader::parse(&loader))
        .await
        .map_err(err)?;
    Ok(manifest
        .versions
        .into_iter()
        .filter(|v| v.kind == "release")
        .filter(|v| supported.as_ref().map_or(true, |s| s.contains(&v.id)))
        .map(|v| v.id)
        .collect())
}

#[tauri::command]
async fn get_instance(state: State<'_, AppState>, id: String) -> Result<Instance, String> {
    Instance::load(&state.dirs, &id).await.map_err(err)
}

#[tauri::command]
async fn update_instance_settings(
    state: State<'_, AppState>,
    id: String,
    min_mem_mb: u32,
    max_mem_mb: u32,
    jvm_args: String,
) -> Result<Instance, String> {
    if min_mem_mb < 256 || max_mem_mb < min_mem_mb || max_mem_mb > 65536 {
        return Err("Memory: min must be at least 256 MB, not above max, and max at most 65536 MB".into());
    }
    let mut instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    instance.min_mem_mb = min_mem_mb;
    instance.max_mem_mb = max_mem_mb;
    instance.extra_jvm_args = jvm_args.split_whitespace().map(String::from).collect();
    instance.save(&state.dirs).await.map_err(err)?;
    Ok(instance)
}

#[tauri::command]
async fn rename_instance(
    state: State<'_, AppState>,
    id: String,
    name: String,
) -> Result<Instance, String> {
    let name = name.trim().to_string();
    if name.is_empty() || name.chars().count() > 40 {
        return Err("The name must have 1 to 40 characters".into());
    }
    let mut instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    instance.name = name;
    instance.save(&state.dirs).await.map_err(err)?;
    Ok(instance)
}

/// Diagnostics package (ZIP): log, crash reports, Java, RAM and the mod list of one instance.
/// No accounts, no tokens, no launcher settings.
#[tauri::command]
async fn export_diagnostics(state: State<'_, AppState>, id: String, path: String) -> Result<(), String> {
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    let game_dir = instance.game_dir(&state.dirs);
    let settings = Settings::load(&state.dirs).await;

    let mut sys = sysinfo::System::new();
    sys.refresh_memory();
    let mb = |b: u64| b / (1024 * 1024);

    let java = match settings.java_path.as_deref().filter(|p| !p.trim().is_empty()) {
        Some(p) => {
            let major = nyx_core::java::java_major(std::path::Path::new(p)).await;
            format!("custom: {p} (Java {})", major.map_or("?".to_string(), |m| m.to_string()))
        }
        None => "automatic (Nyx picks or downloads the right Java)".to_string(),
    };
    let data = diag::strip_secrets(&serde_json::to_value(&instance).map_err(err)?);
    let mut info = String::new();
    info.push_str(&format!("Nyx {}\n", env!("CARGO_PKG_VERSION")));
    info.push_str(&format!("System: {} {}\n", std::env::consts::OS, std::env::consts::ARCH));
    info.push_str(&format!(
        "RAM: {} MB installed, {} MB available\n",
        mb(sys.total_memory()),
        mb(sys.available_memory())
    ));
    info.push_str(&format!("Java: {java}\n"));
    info.push_str(&format!(
        "Instance: {} (Minecraft {}, {})\n",
        instance.name, instance.mc_version, instance.loader.label()
    ));
    info.push_str(&format!(
        "Instance RAM: {} MB minimum, {} MB maximum\n",
        instance.min_mem_mb, instance.max_mem_mb
    ));
    info.push_str(&format!("JVM arguments: {}\n\n", instance.extra_jvm_args.join(" ")));
    info.push_str("Instance data:\n");
    info.push_str(&serde_json::to_string_pretty(&data).map_err(err)?);
    info.push('\n');
    info.push_str("\nThis package contains no accounts, tokens or launcher settings. Secrets in logs are masked.\n");

    let target = std::path::PathBuf::from(path);
    tokio::task::spawn_blocking(move || {
        let files = diag::collect_game_files(&game_dir);
        diag::write_zip(&target, &info, files)
    })
    .await
    .map_err(err)?
}

/// The end of the game's `latest.log` (at most 256 KB).
#[tauri::command]
async fn read_log(state: State<'_, AppState>, id: String) -> Result<String, String> {
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    let path = instance.game_dir(&state.dirs).join("logs").join("latest.log");
    let mut file = match tokio::fs::File::open(&path).await {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
        Err(e) => return Err(err(e)),
    };
    let len = file.metadata().await.map_err(err)?.len();
    let start = len.saturating_sub(256 * 1024);
    if start > 0 {
        file.seek(std::io::SeekFrom::Start(start)).await.map_err(err)?;
    }
    let mut buf = Vec::new();
    file.read_to_end(&mut buf).await.map_err(err)?;
    let text = String::from_utf8_lossy(&buf).into_owned();
    if start > 0 {
        // the first line is probably cut off
        return Ok(text.split_once('\n').map(|(_, rest)| rest.to_string()).unwrap_or_default());
    }
    Ok(text)
}

#[tauri::command]
async fn open_folder(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    let dir = instance.game_dir(&state.dirs);
    std::fs::create_dir_all(&dir).map_err(err)?;
    open_with_system(dir.as_os_str())?;
    Ok(())
}

#[tauri::command]
async fn search_mods(
    state: State<'_, AppState>,
    id: String,
    kind: Kind,
    query: String,
    offset: u32,
) -> Result<Vec<SearchHit>, String> {
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    if kind == Kind::Mod && instance.loader == Loader::Vanilla {
        return Err("Mods need a mod loader. Create an instance with Fabric, Quilt, Forge or NeoForge.".into());
    }
    modrinth::search(
        &state.client,
        &query,
        kind.project_type(),
        Some(&instance.mc_version),
        kind.loaders(instance.loader),
        offset,
    )
    .await
    .map_err(err)
}

/// Like `search_mods`, but with the total number of hits so the page can show page numbers.
#[tauri::command]
async fn search_mods_page(
    state: State<'_, AppState>,
    id: String,
    kind: Kind,
    query: String,
    offset: u32,
) -> Result<modrinth::SearchPage, String> {
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    if kind == Kind::Mod && instance.loader == Loader::Vanilla {
        return Err("Mods need a mod loader. Create an instance with Fabric, Quilt, Forge or NeoForge.".into());
    }
    modrinth::search_page(
        &state.client,
        &query,
        kind.project_type(),
        Some(&instance.mc_version),
        kind.loaders(instance.loader),
        None,
        offset,
    )
    .await
    .map_err(err)
}

#[tauri::command]
async fn list_mods(
    state: State<'_, AppState>,
    id: String,
    kind: Kind,
    world: Option<String>,
) -> Result<Vec<ModEntry>, String> {
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    mods::list(&state.dirs, &instance, kind, world.as_deref()).await.map_err(err)
}

/// The mods of an instance as the profiles see them (file name and on/off).
async fn mod_entries(state: &AppState, instance: &Instance) -> Result<Vec<modprofiles::Entry>, String> {
    let kind: Kind = serde_json::from_value(json!("mod")).map_err(err)?;
    let list = mods::list(&state.dirs, instance, kind, None).await.map_err(err)?;
    Ok(list
        .iter()
        .filter_map(|m| {
            let v = serde_json::to_value(m).ok()?;
            Some(modprofiles::Entry { filename: v["filename"].as_str()?.to_string(), enabled: v["enabled"].as_bool().unwrap_or(true) })
        })
        .collect())
}

fn profiles_path(state: &AppState, instance: &Instance) -> std::path::PathBuf {
    instance.game_dir(&state.dirs).join("nyx-mod-profiles.json")
}

/// The mod profiles of an instance: names, the active one and whether it was changed by hand since.
#[tauri::command]
async fn mod_profiles(state: State<'_, AppState>, id: String) -> Result<serde_json::Value, String> {
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    let entries = mod_entries(&state, &instance).await?;
    Ok(modprofiles::Profiles::load(&profiles_path(&state, &instance)).view(&entries))
}

/// Saves the mods that are on right now as a profile (new or replacing one with the same name) and makes it the active one.
#[tauri::command]
async fn mod_profile_save(state: State<'_, AppState>, id: String, name: String) -> Result<serde_json::Value, String> {
    let name = modprofiles::clean_name(&name)?;
    let _guard = state.mods_lock.lock().await;
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    let entries = mod_entries(&state, &instance).await?;
    let path = profiles_path(&state, &instance);
    let mut profiles = modprofiles::Profiles::load(&path);
    profiles.profiles.insert(name.clone(), modprofiles::current(&entries));
    profiles.active = Some(name);
    profiles.save(&path)?;
    Ok(profiles.view(&entries))
}

/// Switches to a profile: its mods are turned on, all others off. Nothing is deleted or downloaded.
#[tauri::command]
async fn mod_profile_apply(state: State<'_, AppState>, id: String, name: String) -> Result<serde_json::Value, String> {
    if state.active.lock().await.contains(&id) {
        return Err("Stop the instance before switching the mod profile".into());
    }
    let _guard = state.mods_lock.lock().await;
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    let path = profiles_path(&state, &instance);
    let mut profiles = modprofiles::Profiles::load(&path);
    let wanted = profiles.profiles.get(&name).cloned().ok_or_else(|| "This profile does not exist any more".to_string())?;
    let plan = modprofiles::plan(&mod_entries(&state, &instance).await?, &wanted);
    for (files, enabled) in [(&plan.disable, false), (&plan.enable, true)] {
        for file in files {
            let kind: Kind = serde_json::from_value(json!("mod")).map_err(err)?;
            mods::set_enabled(&state.dirs, &instance, kind, None, file, enabled).await.map_err(err)?;
        }
    }
    profiles.active = Some(name);
    profiles.save(&path)?;
    let mut view = profiles.view(&mod_entries(&state, &instance).await?);
    view["enabled"] = json!(plan.enable.len());
    view["disabled"] = json!(plan.disable.len());
    view["missing"] = json!(plan.missing);
    Ok(view)
}

#[tauri::command]
async fn mod_profile_delete(state: State<'_, AppState>, id: String, name: String) -> Result<serde_json::Value, String> {
    let _guard = state.mods_lock.lock().await;
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    let path = profiles_path(&state, &instance);
    let mut profiles = modprofiles::Profiles::load(&path);
    profiles.profiles.remove(&name);
    if profiles.active.as_deref() == Some(name.as_str()) {
        profiles.active = None;
    }
    profiles.save(&path)?;
    Ok(profiles.view(&mod_entries(&state, &instance).await?))
}

#[tauri::command]
async fn list_worlds(state: State<'_, AppState>, id: String) -> Result<Vec<String>, String> {
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    mods::list_worlds(&state.dirs, &instance).await.map_err(err)
}

#[tauri::command]
async fn install_mod(
    state: State<'_, AppState>,
    id: String,
    kind: Kind,
    world: Option<String>,
    project_id: String,
) -> Result<Vec<InstalledMod>, String> {
    let _guard = state.mods_lock.lock().await;
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    mods::install(&state.client, &state.dirs, &instance, kind, world.as_deref(), &project_id)
        .await
        .map_err(err)
}

#[tauri::command]
async fn toggle_mod(
    state: State<'_, AppState>,
    id: String,
    kind: Kind,
    world: Option<String>,
    filename: String,
    enabled: bool,
) -> Result<(), String> {
    let _guard = state.mods_lock.lock().await;
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    mods::set_enabled(&state.dirs, &instance, kind, world.as_deref(), &filename, enabled)
        .await
        .map_err(err)
}

#[tauri::command]
async fn remove_mod(
    state: State<'_, AppState>,
    id: String,
    kind: Kind,
    world: Option<String>,
    filename: String,
) -> Result<(), String> {
    let _guard = state.mods_lock.lock().await;
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    mods::remove(&state.dirs, &instance, kind, world.as_deref(), &filename)
        .await
        .map_err(err)
}

#[tauri::command]
async fn check_updates(
    state: State<'_, AppState>,
    id: String,
    kind: Kind,
    world: Option<String>,
) -> Result<Vec<UpdateInfo>, String> {
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    mods::check_updates(&state.client, &state.dirs, &instance, kind, world.as_deref())
        .await
        .map_err(err)
}

#[tauri::command]
async fn list_versions(
    state: State<'_, AppState>,
    id: String,
    kind: Kind,
    project_id: String,
) -> Result<Vec<VersionInfo>, String> {
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    mods::list_versions(&state.client, &instance, kind, &project_id).await.map_err(err)
}

#[tauri::command]
async fn set_version(
    state: State<'_, AppState>,
    id: String,
    kind: Kind,
    world: Option<String>,
    filename: String,
    version_id: String,
) -> Result<InstalledMod, String> {
    let _guard = state.mods_lock.lock().await;
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    mods::set_version(
        &state.client,
        &state.dirs,
        &instance,
        kind,
        world.as_deref(),
        &filename,
        &version_id,
    )
    .await
    .map_err(err)
}

#[tauri::command]
async fn search_modpacks(
    state: State<'_, AppState>,
    query: String,
    offset: u32,
) -> Result<Vec<SearchHit>, String> {
    modrinth::search(&state.client, &query, "modpack", None, Some(&modpack::MODPACK_LOADERS), offset)
        .await
        .map_err(err)
}

/// Like `search_modpacks`, but with the total number of hits.
#[tauri::command]
async fn search_modpacks_page(
    state: State<'_, AppState>,
    query: String,
    offset: u32,
) -> Result<modrinth::SearchPage, String> {
    modrinth::search_page(&state.client, &query, "modpack", None, Some(&modpack::MODPACK_LOADERS), None, offset)
        .await
        .map_err(err)
}

/// Creates an instance from a `.mrpack` file. Progress comes as `import-progress` events.
#[tauri::command]
async fn import_modpack(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> Result<Instance, String> {
    modpack::import_mrpack(&state.client, &state.dirs, std::path::Path::new(&path), move |done, total| {
        let _ = app.emit("import-progress", json!({ "done": done, "total": total }));
    })
    .await
    .map_err(err)
}

#[tauri::command]
async fn install_modpack(
    app: AppHandle,
    state: State<'_, AppState>,
    project_id: String,
) -> Result<Instance, String> {
    modpack::install_modpack(&state.client, &state.dirs, &project_id, move |done, total| {
        let _ = app.emit("import-progress", json!({ "done": done, "total": total }));
    })
    .await
    .map_err(err)
}

#[tauri::command]
async fn get_settings(state: State<'_, AppState>) -> Result<Settings, String> {
    Ok(Settings::load(&state.dirs).await)
}

#[tauri::command]
async fn save_settings(
    state: State<'_, AppState>,
    default_min_mem_mb: u32,
    default_max_mem_mb: u32,
    java_path: Option<String>,
) -> Result<Settings, String> {
    if default_min_mem_mb < 256 || default_max_mem_mb < default_min_mem_mb || default_max_mem_mb > 65536 {
        return Err("Memory: min must be at least 256 MB, not above max, and max at most 65536 MB".into());
    }
    let java_path = java_path.map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
    if let Some(p) = &java_path {
        if nyx_core::java::java_major(std::path::Path::new(p)).await.is_none() {
            return Err("This is not a working Java executable".into());
        }
    }
    let mut settings = Settings::load(&state.dirs).await;
    settings.default_min_mem_mb = default_min_mem_mb;
    settings.default_max_mem_mb = default_max_mem_mb;
    settings.java_path = java_path;
    settings.save(&state.dirs).await.map_err(err)?;
    Ok(settings)
}

/// Folders of a game folder that belong to what was played, not to how the instance is set up.
const PLAY_DATA: [&str; 6] = ["saves", "screenshots", "logs", "crash-reports", ".nyx-sync", "backups"];

/// Copies an instance. With `keep_worlds` false the copy has the mods, settings and server list but no worlds,
/// screenshots, logs or sync snapshots.
#[tauri::command]
async fn duplicate_instance(state: State<'_, AppState>, id: String, keep_worlds: Option<bool>) -> Result<Instance, String> {
    if state.active.lock().await.contains(&id) {
        return Err("Stop the instance before duplicating it".into());
    }
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    let copy = instance.duplicate(&state.dirs).await.map_err(err)?;
    if keep_worlds == Some(false) {
        let dir = copy.game_dir(&state.dirs);
        tauri::async_runtime::spawn_blocking(move || {
            for sub in PLAY_DATA {
                let _ = std::fs::remove_dir_all(dir.join(sub));
            }
        })
        .await
        .map_err(err)?;
    }
    Ok(copy)
}

/// What another instance has that can be copied into this one (preview of the import dialog).
#[tauri::command]
async fn import_preview(
    state: State<'_, AppState>,
    from_id: String,
    to_id: String,
) -> Result<serde_json::Value, String> {
    let from = Instance::load(&state.dirs, &from_id).await.map_err(err)?;
    let to = Instance::load(&state.dirs, &to_id).await.map_err(err)?;
    let from_dir = from.game_dir(&state.dirs);
    let items = tauri::async_runtime::spawn_blocking(move || ui_settings::import_preview(&from_dir))
        .await
        .map_err(err)?;
    Ok(json!({
        "items": items,
        "same_version": from.mc_version == to.mc_version,
        "same_loader": from.loader == to.loader,
    }))
}

fn import_opts(merge_servers: bool) -> syncx::Opts {
    syncx::Opts {
        merge_servers,
        // the lock file of a world and the theme pack, which Nyx makes for every instance itself
        skip: vec!["session.lock".into(), ui_settings::MENU_PACK_NAME.into()],
        keep: 5,
    }
}

fn sync_opts(doc: &serde_json::Value) -> syncx::Opts {
    import_opts(syncx::merge_servers_setting(doc) && !syncx::shared(doc))
}

/// What a copy did, for the toast: the files, their size and whether it can be undone.
fn applied_json(done: &syncx::Applied) -> serde_json::Value {
    json!({ "files": done.files, "bytes": done.bytes, "snapshot": done.snapshot.is_some() })
}

/// Copies settings and files (see `ui_settings::IMPORT_CATEGORIES`) from one instance into another.
/// Replaced files are kept in a snapshot (see `sync_undo`).
#[tauri::command]
async fn import_from_instance(
    state: State<'_, AppState>,
    from_id: String,
    to_id: String,
    categories: Vec<String>,
    merge_servers: Option<bool>,
) -> Result<serde_json::Value, String> {
    if from_id == to_id {
        return Err("Choose another instance".into());
    }
    {
        let active = state.active.lock().await;
        if active.contains(&from_id) || active.contains(&to_id) {
            return Err("Close the game of both instances before importing".into());
        }
    }
    let from = Instance::load(&state.dirs, &from_id).await.map_err(err)?;
    let to = Instance::load(&state.dirs, &to_id).await.map_err(err)?;
    let (from_dir, to_dir) = (from.game_dir(&state.dirs), to.game_dir(&state.dirs));
    let opts = import_opts(merge_servers.unwrap_or(false));
    let job = syncx::Job { from: from_dir, categories, label: from.name.clone() };
    let done = tauri::async_runtime::spawn_blocking(move || syncx::apply_jobs(&to_dir, &[job], &opts))
        .await
        .map_err(err)??;
    Ok(applied_json(&done))
}

/// An instance of another launcher, only if detection still finds it (the UI cannot name any other folder).
async fn external_source(
    launcher: String,
    game_dir: String,
    extra: Option<String>,
) -> Result<launchers::ExternalInstance, String> {
    let extra: Vec<std::path::PathBuf> = extra.into_iter().map(Into::into).collect();
    let found = tokio::task::spawn_blocking(move || launchers::detect(&extra)).await.map_err(err)?;
    found
        .into_iter()
        .filter(|l| l.name == launcher)
        .flat_map(|l| l.instances)
        .find(|i| i.game_dir == game_dir)
        .ok_or_else(|| "this instance was not found any more".to_string())
}

/// What an instance of another launcher has that can be copied into `to_id` (preview of the import dialog).
#[tauri::command]
async fn import_preview_external(
    state: State<'_, AppState>,
    launcher: String,
    game_dir: String,
    extra: Option<String>,
    to_id: String,
) -> Result<serde_json::Value, String> {
    let ext = external_source(launcher, game_dir, extra).await?;
    let to = Instance::load(&state.dirs, &to_id).await.map_err(err)?;
    let from_dir = std::path::PathBuf::from(&ext.game_dir);
    let items = tauri::async_runtime::spawn_blocking(move || ui_settings::import_preview(&from_dir))
        .await
        .map_err(err)?;
    Ok(json!({
        "items": items,
        "same_version": ext.mc_version == to.mc_version,
        "same_loader": Loader::parse(&ext.loader) == to.loader,
    }))
}

/// Copies settings and files of an instance of another launcher into `to_id`. The other launcher is not changed.
#[tauri::command]
async fn import_from_external(
    state: State<'_, AppState>,
    launcher: String,
    game_dir: String,
    extra: Option<String>,
    to_id: String,
    categories: Vec<String>,
    merge_servers: Option<bool>,
) -> Result<serde_json::Value, String> {
    if state.active.lock().await.contains(&to_id) {
        return Err("Close the game of this instance before importing".into());
    }
    let ext = external_source(launcher.clone(), game_dir, extra).await?;
    let to = Instance::load(&state.dirs, &to_id).await.map_err(err)?;
    let to_dir = to.game_dir(&state.dirs);
    let opts = import_opts(merge_servers.unwrap_or(false));
    let job = syncx::Job { from: std::path::PathBuf::from(&ext.game_dir), categories, label: format!("{launcher}: {}", ext.name) };
    let done = tauri::async_runtime::spawn_blocking(move || syncx::apply_jobs(&to_dir, &[job], &opts))
        .await
        .map_err(err)??;
    Ok(applied_json(&done))
}

/// The shared store of the shared sync: a folder next to settings.json. Set once at start-up.
static SYNC_STORE: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

fn sync_store() -> Result<std::path::PathBuf, String> {
    SYNC_STORE.get().cloned().ok_or_else(|| "the sync folder is not ready yet".to_string())
}

/// The shared sync (no source). Taking in copies the shared settings from the store into the instance;
/// handing back (when its game ends) copies the instance's settings into the store, so the last instance
/// that ends a game wins. Empty when the instance does not take part or nothing is shared.
async fn shared_groups(state: &AppState, doc: &serde_json::Value, id: &str, reverse: bool) -> Result<Vec<SyncGroup>, String> {
    if !syncx::joined(doc, id) {
        return Ok(Vec::new());
    }
    let me = Instance::load(&state.dirs, id).await.map_err(err)?;
    let is_modpack = serde_json::to_value(&me).map(|v| !v["modpack"].is_null()).unwrap_or(false);
    let categories = syncx::shared_categories(doc, is_modpack);
    if categories.is_empty() {
        return Ok(Vec::new());
    }
    let my_dir = me.game_dir(&state.dirs);
    let store = sync_store()?;
    if reverse {
        return Ok(vec![SyncGroup {
            to_id: String::new(),
            to_dir: store,
            to_name: "Gemeinsam".into(),
            jobs: vec![syncx::Job { from: my_dir, categories, label: me.name.clone() }],
        }]);
    }
    Ok(vec![SyncGroup {
        to_id: id.to_string(),
        to_dir: my_dir,
        to_name: me.name.clone(),
        jobs: vec![syncx::Job { from: store, categories, label: "Gemeinsam".into() }],
    }])
}

/// Where the synced settings go: one folder and what is copied into it from which instances.
#[derive(Clone)]
struct SyncGroup {
    to_id: String,
    to_dir: std::path::PathBuf,
    to_name: String,
    jobs: Vec<syncx::Job>,
}

/// What a sync of instance `id` does (Settings > Instance sync).
/// Forward: `id` takes over the synced settings of its sources.
/// Reverse: `id` hands its settings back to the sources (used when the game ends).
/// Empty when syncing is off, `id` is not part of it (never sync, other group or tag), a source is gone
/// or its game is running. Modpack instances never get the mod settings (they ship their own).
async fn sync_groups(state: &AppState, doc: &serde_json::Value, id: &str, reverse: bool) -> Result<Vec<SyncGroup>, String> {
    if syncx::shared(doc) {
        return shared_groups(state, doc, id, reverse).await;
    }
    if !syncx::is_target(doc, id) {
        return Ok(Vec::new());
    }
    let me = Instance::load(&state.dirs, id).await.map_err(err)?;
    let is_modpack = serde_json::to_value(&me).map(|v| !v["modpack"].is_null()).unwrap_or(false);
    let my_dir = me.game_dir(&state.dirs);
    let mut groups = Vec::new();
    let mut jobs = Vec::new();
    for plan in syncx::plans(doc, is_modpack) {
        if plan.source == id || state.active.lock().await.contains(&plan.source) {
            continue;
        }
        let Ok(source) = Instance::load(&state.dirs, &plan.source).await else { continue };
        let source_dir = source.game_dir(&state.dirs);
        if reverse {
            // an instance that is switched off is never written to
            if syncx::never(doc, &plan.source) {
                continue;
            }
            groups.push(SyncGroup {
                to_id: plan.source.clone(),
                to_dir: source_dir,
                to_name: source.name.clone(),
                jobs: vec![syncx::Job { from: my_dir.clone(), categories: plan.categories, label: me.name.clone() }],
            });
        } else {
            jobs.push(syncx::Job { from: source_dir, categories: plan.categories, label: source.name.clone() });
        }
    }
    if !reverse && !jobs.is_empty() {
        groups.push(SyncGroup { to_id: id.to_string(), to_dir: my_dir, to_name: me.name.clone(), jobs });
    }
    Ok(groups)
}

/// Preview of a sync: per destination and category how many files are new, replaced or the same. Nothing is written.
async fn sync_preview_of(groups: Vec<SyncGroup>, opts: syncx::Opts) -> Result<Vec<serde_json::Value>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut out = Vec::new();
        for g in groups {
            let changes = syncx::plan_jobs(&g.to_dir, &g.jobs, &opts)?;
            let mut summary = syncx::summarize(&changes);
            summary["to"] = json!(g.to_name);
            summary["to_id"] = json!(g.to_id);
            summary["from"] = json!(g.jobs.iter().map(|j| j.label.clone()).collect::<Vec<_>>().join(", "));
            out.push(summary);
        }
        Ok::<_, String>(out)
    })
    .await
    .map_err(err)?
}

/// Runs a sync. `None` when there was nothing to do (see `sync_groups`).
async fn run_sync(
    state: &AppState,
    doc: &serde_json::Value,
    id: &str,
    reverse: bool,
) -> Result<Option<serde_json::Value>, String> {
    let groups = sync_groups(state, doc, id, reverse).await?;
    if groups.is_empty() {
        return Ok(None);
    }
    let opts = sync_opts(doc);
    let (mut files, mut bytes, mut snapshot) = (0u64, 0u64, false);
    let (mut from, mut to, mut to_ids) = (Vec::new(), Vec::new(), Vec::new());
    for g in groups {
        from.extend(g.jobs.iter().map(|j| j.label.clone()));
        to.push(g.to_name.clone());
        if !g.to_id.is_empty() {
            to_ids.push(g.to_id.clone());
        }
        let opts = opts.clone();
        let done = tauri::async_runtime::spawn_blocking(move || syncx::apply_jobs(&g.to_dir, &g.jobs, &opts))
            .await
            .map_err(err)??;
        files += done.files;
        bytes += done.bytes;
        snapshot |= done.snapshot.is_some();
    }
    Ok(Some(json!({
        "from": from.join(", "), "to": to.join(", "), "to_ids": to_ids,
        "files": files, "bytes": bytes, "snapshot": snapshot, "reverse": reverse,
    })))
}

/// The game of `id` just ended: Settings > Instance sync > "When the game ends".
/// `ask` tells the window to show a preview, `auto` syncs right away. Never fails the caller.
async fn sync_after_exit(state: &AppState, app: &AppHandle, doc: &serde_json::Value, id: &str) {
    // the shared sync writes the settings back as soon as a game ends
    let shared = syncx::shared(doc);
    let mode = if shared { "auto" } else { syncx::after_exit(doc) };
    if mode == "off" {
        return;
    }
    let reverse = shared || syncx::reverse(doc);
    let groups = match sync_groups(state, doc, id, reverse).await {
        Ok(g) if !g.is_empty() => g,
        _ => return,
    };
    let pending = match sync_preview_of(groups, sync_opts(doc)).await {
        Ok(list) => list.iter().map(|t| t["pending"].as_u64().unwrap_or(0)).sum::<u64>(),
        Err(e) => {
            eprintln!("instance sync: {e}");
            return;
        }
    };
    if pending == 0 {
        return;
    }
    if mode == "ask" {
        let _ = app.emit("sync", json!({ "id": id, "state": "offer", "reverse": reverse, "pending": pending }));
        return;
    }
    match run_sync(state, doc, id, reverse).await {
        Ok(Some(result)) => {
            let _ = app.emit("sync", json!({ "id": id, "state": "done", "reverse": reverse, "result": result }));
        }
        Ok(None) => {}
        Err(e) => eprintln!("instance sync: {e}"),
    }
}

/// Takes over the synced settings into one instance: right after it was created, or for
/// "Copy to all instances now". With `reverse` the instance hands its settings back to the sources instead.
/// Returns null when there was nothing to copy.
#[tauri::command]
async fn sync_instance(
    state: State<'_, AppState>,
    ui: State<'_, UiState>,
    id: String,
    reverse: Option<bool>,
) -> Result<serde_json::Value, String> {
    if state.active.lock().await.contains(&id) {
        return Err("Close the game of this instance before syncing it".into());
    }
    let doc = ui_settings::load(&ui.paths).settings;
    Ok(run_sync(&state, &doc, &id, reverse.unwrap_or(false)).await?.unwrap_or(serde_json::Value::Null))
}

/// What `sync_instance` would do, without writing anything.
#[tauri::command]
async fn sync_preview(
    state: State<'_, AppState>,
    ui: State<'_, UiState>,
    id: String,
    reverse: Option<bool>,
) -> Result<serde_json::Value, String> {
    let reverse = reverse.unwrap_or(false);
    let doc = ui_settings::load(&ui.paths).settings;
    let groups = sync_groups(&state, &doc, &id, reverse).await?;
    let targets = sync_preview_of(groups, sync_opts(&doc)).await?;
    let pending: u64 = targets.iter().map(|t| t["pending"].as_u64().unwrap_or(0)).sum();
    Ok(json!({ "reverse": reverse, "pending": pending, "targets": targets }))
}

/// The snapshots of an instance (newest first): what a sync or an import replaced.
#[tauri::command]
async fn sync_snapshots(state: State<'_, AppState>, id: String) -> Result<Vec<serde_json::Value>, String> {
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    let dir = instance.game_dir(&state.dirs);
    tauri::async_runtime::spawn_blocking(move || syncx::list_snapshots(&dir)).await.map_err(err)
}

/// Puts the files of the newest snapshot back and removes what the sync created. Null when there is none.
#[tauri::command]
async fn sync_undo(state: State<'_, AppState>, id: String) -> Result<serde_json::Value, String> {
    if state.active.lock().await.contains(&id) {
        return Err("Close the game of this instance before undoing".into());
    }
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    let dir = instance.game_dir(&state.dirs);
    let undone = tauri::async_runtime::spawn_blocking(move || syncx::undo(&dir, None)).await.map_err(err)??;
    Ok(match undone {
        Some(u) => json!({ "restored": u.restored, "removed": u.removed, "label": u.label }),
        None => serde_json::Value::Null,
    })
}

// ---- Bedrock Edition instances (Windows), see bedrock.rs ----

#[tauri::command]
fn bedrock_state(ui: State<'_, UiState>) -> serde_json::Value {
    bedrock::state(&ui.paths.root)
}

#[tauri::command]
fn bedrock_create(ui: State<'_, UiState>, name: String) -> Result<serde_json::Value, String> {
    bedrock::create(&ui.paths.root, &name)
}

#[tauri::command]
fn bedrock_rename(ui: State<'_, UiState>, id: String, name: String) -> Result<(), String> {
    bedrock::rename(&ui.paths.root, &id, &name)
}

#[tauri::command]
async fn bedrock_delete(ui: State<'_, UiState>, id: String) -> Result<(), String> {
    let root = ui.paths.root.clone();
    tauri::async_runtime::spawn_blocking(move || bedrock::delete(&root, &id)).await.map_err(err)?
}

#[tauri::command]
async fn bedrock_duplicate(ui: State<'_, UiState>, id: String) -> Result<serde_json::Value, String> {
    let root = ui.paths.root.clone();
    tauri::async_runtime::spawn_blocking(move || bedrock::duplicate(&root, &id)).await.map_err(err)?
}

#[tauri::command]
async fn bedrock_play(ui: State<'_, UiState>, id: String) -> Result<(), String> {
    let root = ui.paths.root.clone();
    tauri::async_runtime::spawn_blocking(move || bedrock::play(&root, &id)).await.map_err(err)?
}

#[tauri::command]
async fn bedrock_restore(ui: State<'_, UiState>) -> Result<(), String> {
    let root = ui.paths.root.clone();
    tauri::async_runtime::spawn_blocking(move || bedrock::restore(&root)).await.map_err(err)?
}

#[tauri::command]
async fn bedrock_details(ui: State<'_, UiState>, id: String) -> Result<serde_json::Value, String> {
    let root = ui.paths.root.clone();
    tauri::async_runtime::spawn_blocking(move || bedrock::details(&root, &id)).await.map_err(err)?
}

#[tauri::command]
fn bedrock_open_folder(ui: State<'_, UiState>, id: String) -> Result<(), String> {
    bedrock::open_folder(&ui.paths.root, &id)
}

#[tauri::command]
async fn bedrock_import_file(ui: State<'_, UiState>, id: String, path: String) -> Result<(), String> {
    let root = ui.paths.root.clone();
    tauri::async_runtime::spawn_blocking(move || bedrock::import_file(&root, &id, &path)).await.map_err(err)?
}

#[tauri::command]
async fn loader_versions(
    state: State<'_, AppState>,
    loader: String,
    mc_version: String,
) -> Result<Vec<String>, String> {
    loaders::loader_versions(&state.client, Loader::parse(&loader), &mc_version)
        .await
        .map_err(err)
}

#[tauri::command]
async fn change_installation(
    state: State<'_, AppState>,
    id: String,
    mc_version: String,
    loader: String,
    loader_version: Option<String>,
) -> Result<Instance, String> {
    if state.active.lock().await.contains(&id) {
        return Err("Stop the instance before changing it".into());
    }
    let loader = Loader::parse(&loader);
    let manifest = fetch_manifest_cached(&state.client, &state.dirs).await.map_err(err)?;
    if manifest.find(&mc_version).is_none() {
        return Err(format!("unknown Minecraft version {mc_version}"));
    }
    if let Some(supported) = loaders::supported_game_versions(&state.client, loader).await.map_err(err)? {
        if !supported.contains(&mc_version) {
            return Err(format!("{} does not support Minecraft {mc_version}", loader.label()));
        }
    }
    let mut instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    instance
        .change_installation(&state.dirs, mc_version, loader, loader_version)
        .await
        .map_err(err)?;
    Ok(instance)
}

/// Custom icons of all instances as data URLs, by instance id.
#[tauri::command]
async fn get_icons(state: State<'_, AppState>) -> Result<HashMap<String, String>, String> {
    let mut out = HashMap::new();
    for instance in Instance::list(&state.dirs).await.map_err(err)? {
        if let Some(url) = instance.icon_data_url(&state.dirs).await {
            out.insert(instance.id.clone(), url);
        }
    }
    Ok(out)
}

#[tauri::command]
async fn set_icon(state: State<'_, AppState>, id: String, path: String) -> Result<String, String> {
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    instance.set_icon(&state.dirs, std::path::Path::new(&path)).await.map_err(err)
}

#[tauri::command]
async fn clear_icon(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    instance.clear_icon(&state.dirs).await.map_err(err)
}

#[tauri::command]
async fn list_world_infos(state: State<'_, AppState>, id: String) -> Result<Vec<WorldInfo>, String> {
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    files::list_world_infos(&state.dirs, &instance).await.map_err(err)
}

#[tauri::command]
async fn open_world_folder(state: State<'_, AppState>, id: String, folder: String) -> Result<(), String> {
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    let dir = files::world_dir(&state.dirs, &instance, &folder).await.map_err(err)?;
    files::reveal(&dir).map_err(err)
}

#[tauri::command]
async fn list_files(state: State<'_, AppState>, id: String, rel: String) -> Result<Vec<FileEntry>, String> {
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    files::list_dir(&state.dirs, &instance, &rel).await.map_err(err)
}

#[tauri::command]
async fn delete_file(state: State<'_, AppState>, id: String, rel: String) -> Result<(), String> {
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    files::delete_path(&state.dirs, &instance, &rel).await.map_err(err)
}

#[tauri::command]
async fn open_path(state: State<'_, AppState>, id: String, rel: String) -> Result<(), String> {
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    let path = files::resolve(&state.dirs, &instance, &rel).map_err(err)?;
    if rel.is_empty() {
        std::fs::create_dir_all(&path).map_err(err)?;
    }
    files::reveal(&path).map_err(err)
}

#[tauri::command]
async fn add_files(
    state: State<'_, AppState>,
    id: String,
    rel: String,
    paths: Vec<String>,
) -> Result<usize, String> {
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    files::add_files(&state.dirs, &instance, &rel, &paths).await.map_err(err)
}

#[tauri::command]
async fn export_mrpack(
    state: State<'_, AppState>,
    id: String,
    path: String,
) -> Result<modpack::ExportSummary, String> {
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    modpack::export_mrpack(&state.client, &state.dirs, &instance, std::path::Path::new(&path))
        .await
        .map_err(err)
}

/// Whether this build has a client ID and whether the user set their own.
/// The ID itself is never sent to the page, so it cannot be read in the launcher.
#[tauri::command]
async fn get_client_info(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    let custom = Settings::load(&state.dirs).await.client_id.is_some_and(|id| !id.trim().is_empty());
    Ok(json!({ "built_in": nyx_core::config::built_in_client_id().is_some(), "custom": custom }))
}

#[tauri::command]
async fn save_client_id(state: State<'_, AppState>, client_id: String) -> Result<(), String> {
    let id = client_id.trim().to_string();
    let valid = id.len() == 36 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    if !id.is_empty() && !valid {
        return Err("A client ID looks like 00000000-0000-0000-0000-000000000000".into());
    }
    let mut settings = Settings::load(&state.dirs).await;
    settings.client_id = if id.is_empty() { None } else { Some(id) };
    settings.save(&state.dirs).await.map_err(err)
}

/// Opens the Microsoft login page in the browser. Only Microsoft addresses are allowed.
#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    const ALLOWED: [&str; 5] = [
        "https://www.minecraft.net/",
        "https://modrinth.com/",
        "https://www.microsoft.com/",
        "https://microsoft.com/",
        "https://login.microsoftonline.com/",
    ];
    if !ALLOWED.iter().any(|p| url.starts_with(p)) || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("This address is not allowed".into());
    }
    open_with_system(std::ffi::OsStr::new(&url))?;
    Ok(())
}

#[tauri::command]
async fn list_accounts(state: State<'_, AppState>) -> Result<Vec<accounts::AccountView>, String> {
    Ok(Store::load(&state.dirs).await.map_err(err)?.views())
}

#[tauri::command]
async fn add_offline_account(state: State<'_, AppState>, name: String) -> Result<(), String> {
    let mut store = Store::load(&state.dirs).await.map_err(err)?;
    store.add_offline(&name).map_err(err)?;
    store.save(&state.dirs).await.map_err(err)
}

#[tauri::command]
async fn set_active_account(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let mut store = Store::load(&state.dirs).await.map_err(err)?;
    store.set_active(&id).map_err(err)?;
    store.save(&state.dirs).await.map_err(err)
}

#[tauri::command]
async fn remove_account(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let mut store = Store::load(&state.dirs).await.map_err(err)?;
    store.remove(&id);
    store.save(&state.dirs).await.map_err(err)
}

/// Signs in with another Microsoft account (the code and link come as a `login-code` event).
#[tauri::command]
async fn login(app: AppHandle, state: State<'_, AppState>) -> Result<String, String> {
    let cid = client_id(&state.dirs).await?;
    let account = accounts::add_microsoft(&state.client, &cid, &state.dirs, |dc| {
        let _ = app.emit(
            "login-code",
            json!({ "url": dc.verification_uri, "code": dc.user_code }),
        );
    })
    .await
    .map_err(err)?;
    Ok(account.name)
}

/// Search on Modrinth without an instance (the Discover page).
#[tauri::command]
async fn discover_search(
    state: State<'_, AppState>,
    project_type: String,
    query: String,
    mc_version: Option<String>,
    loader: Option<String>,
    sort: Option<String>,
    offset: u32,
) -> Result<modrinth::SearchPage, String> {
    const TYPES: [&str; 5] = ["mod", "modpack", "resourcepack", "shader", "datapack"];
    if !TYPES.contains(&project_type.as_str()) {
        return Err("unknown project type".into());
    }
    let loaders = if matches!(project_type.as_str(), "mod" | "modpack") {
        loader.as_deref().map(Loader::parse).and_then(|l| l.modrinth_loaders())
    } else {
        None
    };
    modrinth::search_page(&state.client, &query, &project_type, mc_version.as_deref(), loaders, sort.as_deref(), offset)
        .await
        .map_err(err)
}

/// Facet groups from the page: only plain tokens like `categories:fabric` or `client_side:required` get through.
fn clean_facets(groups: Vec<Vec<String>>) -> Result<Vec<Vec<String>>, String> {
    let ok = |s: &str| {
        !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || "._-:+!=".contains(c))
    };
    let mut out = Vec::new();
    for g in groups.into_iter().take(40) {
        let g: Vec<String> = g.into_iter().take(40).collect();
        if g.is_empty() {
            continue;
        }
        if !g.iter().all(|s| ok(s)) {
            return Err("invalid filter".into());
        }
        out.push(g);
    }
    Ok(out)
}

/// One Modrinth search with free facets, sort order and page size (like the filters on the website).
async fn modrinth_search_raw(
    client: &reqwest::Client,
    project_type: &str,
    query: &str,
    mut facets: Vec<Vec<String>>,
    sort: Option<&str>,
    offset: u32,
    limit: u32,
) -> Result<serde_json::Value, String> {
    facets.insert(0, vec![format!("project_type:{project_type}")]);
    let index = match sort {
        Some(s @ ("relevance" | "downloads" | "follows" | "newest" | "updated")) => s,
        _ => "relevance",
    };
    let resp = client
        .get("https://api.modrinth.com/v2/search")
        .query(&[
            ("query", query.to_string()),
            ("facets", serde_json::to_string(&facets).map_err(err)?),
            ("index", index.to_string()),
            ("offset", offset.min(9900).to_string()),
            ("limit", limit.clamp(5, 100).to_string()),
        ])
        .send()
        .await
        .map_err(err)?;
    if !resp.status().is_success() {
        return Err(format!("Modrinth answered with {}", resp.status()));
    }
    let body = resp.bytes().await.map_err(err)?;
    serde_json::from_slice(&body).map_err(err)
}

/// Discover page: search with the Modrinth filters (categories, loaders, environment, version, open source).
#[tauri::command]
async fn discover_search_ex(
    state: State<'_, AppState>,
    project_type: String,
    query: String,
    facets: Vec<Vec<String>>,
    sort: Option<String>,
    offset: u32,
    limit: Option<u32>,
) -> Result<serde_json::Value, String> {
    const TYPES: [&str; 5] = ["mod", "modpack", "resourcepack", "shader", "datapack"];
    if !TYPES.contains(&project_type.as_str()) {
        return Err("unknown project type".into());
    }
    let facets = clean_facets(facets)?;
    modrinth_search_raw(&state.client, &project_type, &query, facets, sort.as_deref(), offset, limit.unwrap_or(20)).await
}

/// "Add content" of an instance: the game version and loader of the instance are always applied, the rest comes from the filters.
#[tauri::command]
async fn search_mods_ex(
    state: State<'_, AppState>,
    id: String,
    kind: Kind,
    query: String,
    facets: Vec<Vec<String>>,
    sort: Option<String>,
    offset: u32,
    limit: Option<u32>,
) -> Result<serde_json::Value, String> {
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    if kind == Kind::Mod && instance.loader == Loader::Vanilla {
        return Err("Mods need a mod loader. Create an instance with Fabric, Quilt, Forge or NeoForge.".into());
    }
    let mut all = clean_facets(facets)?;
    all.push(vec![format!("versions:{}", instance.mc_version)]);
    let loaders: Option<Vec<String>> = kind.loaders(instance.loader).map(|l| l.iter().map(|s| s.to_string()).collect());
    if let Some(l) = loaders.filter(|l| !l.is_empty()) {
        all.push(l.into_iter().map(|x| format!("categories:{x}")).collect());
    }
    let project_type = kind.project_type().to_string();
    modrinth_search_raw(&state.client, &project_type, &query, all, sort.as_deref(), offset, limit.unwrap_or(20)).await
}

/// Categories, loaders and game versions of Modrinth, for the filter panel.
#[tauri::command]
async fn modrinth_tags(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    async fn get(client: &reqwest::Client, what: &str) -> Result<serde_json::Value, String> {
        let resp = client.get(format!("https://api.modrinth.com/v2/tag/{what}")).send().await.map_err(err)?;
        if !resp.status().is_success() {
            return Err(format!("Modrinth answered with {}", resp.status()));
        }
        let body = resp.bytes().await.map_err(err)?;
        serde_json::from_slice(&body).map_err(err)
    }
    let (cats, loaders, versions) = tokio::try_join!(
        get(&state.client, "category"),
        get(&state.client, "loader"),
        get(&state.client, "game_version"),
    )?;
    let slim = |v: &serde_json::Value, keys: &[&str]| -> Vec<serde_json::Value> {
        v.as_array()
            .map(|a| {
                a.iter()
                    .map(|x| {
                        let mut o = serde_json::Map::new();
                        for k in keys {
                            o.insert((*k).to_string(), x[*k].clone());
                        }
                        serde_json::Value::Object(o)
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    Ok(json!({
        "categories": slim(&cats, &["name", "project_type", "header"]),
        "loaders": slim(&loaders, &["name", "supported_project_types"]),
        "game_versions": slim(&versions, &["version", "version_type"]),
    }))
}

/// First of these keys that holds a text (the data of the pack comes from `nyx-core`, so the names are looked up).
fn text_of(v: &serde_json::Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| v[*k].as_str().filter(|s| !s.is_empty()).map(String::from))
}

/// What updating a modpack instance would change: added, changed and removed mods, other files of the pack
/// and the game and loader versions. Nothing is installed.
#[tauri::command]
async fn modpack_changes(state: State<'_, AppState>, id: String) -> Result<serde_json::Value, String> {
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    let info = modpack::check_modpack_update(&state.client, &instance)
        .await
        .map_err(err)?
        .ok_or_else(|| "There is no update".to_string())?;
    let info = serde_json::to_value(&info).map_err(err)?;
    let inst = serde_json::to_value(&instance).map_err(err)?;
    let pack = &inst["modpack"];
    let project = text_of(&info, &["project_id", "projectId"]).or_else(|| text_of(pack, &["project_id", "projectId", "project"]));
    let Some(project) = project else {
        let keys: Vec<&str> = pack.as_object().map(|o| o.keys().map(String::as_str).collect()).unwrap_or_default();
        return Err(format!("The pack of this instance has no project (found: {})", keys.join(", ")));
    };
    let current_id = text_of(pack, &["version_id", "versionId", "version"]);
    let current = text_of(&info, &["current"]).or_else(|| text_of(pack, &["version_number"])).unwrap_or_default();
    let latest = text_of(&info, &["latest"]).ok_or_else(|| "The newest version is not known".to_string())?;
    let mut changes = packdiff::changes(&state.client, &project, current_id.as_deref(), &current, &latest).await?;
    changes["title"] = info["title"].clone();
    Ok(changes)
}

#[tauri::command]
async fn check_modpack_update(
    state: State<'_, AppState>,
    id: String,
) -> Result<Option<modpack::ModpackUpdate>, String> {
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    modpack::check_modpack_update(&state.client, &instance).await.map_err(err)
}

/// Updates a modpack instance. Progress comes as `import-progress` events.
#[tauri::command]
async fn update_modpack(app: AppHandle, state: State<'_, AppState>, id: String) -> Result<Instance, String> {
    if state.active.lock().await.contains(&id) {
        return Err("Stop the instance before updating it".into());
    }
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    modpack::update_modpack(&state.client, &state.dirs, &instance, move |done, total| {
        let _ = app.emit("import-progress", json!({ "done": done, "total": total }));
    })
    .await
    .map_err(err)
}

/// The skin of an account as a `data:` URL, if it has a custom one.
#[tauri::command]
async fn get_skin(state: State<'_, AppState>, uuid: String) -> Result<Option<String>, String> {
    Ok(skins::skin_png(&state.client, &state.dirs, &uuid)
        .await
        .ok()
        .map(|bytes| nyx_core::instance::data_url("image/png", &bytes)))
}

/// Instances of other launchers on this computer.
#[tauri::command]
async fn detect_launchers(extra: Option<String>) -> Result<Vec<launchers::ExternalLauncher>, String> {
    let extra: Vec<std::path::PathBuf> = extra.into_iter().map(Into::into).collect();
    tokio::task::spawn_blocking(move || launchers::detect(&extra)).await.map_err(err)
}

/// Copies an instance of another launcher into a new Nyx instance.
#[tauri::command]
async fn import_external(
    state: State<'_, AppState>,
    launcher: String,
    game_dir: String,
    extra: Option<String>,
) -> Result<Instance, String> {
    let extra: Vec<std::path::PathBuf> = extra.into_iter().map(Into::into).collect();
    launchers::import(&state.dirs, &launcher, &game_dir, extra).await.map_err(err)
}

/// Kills the running game of this instance.
#[tauri::command]
async fn stop(state: State<'_, AppState>, id: String) -> Result<(), String> {
    if let Some(tx) = state.running.lock().await.remove(&id) {
        let _ = tx.send(());
    }
    Ok(())
}

async fn prepare_play(
    dirs: &Dirs,
    client: &reqwest::Client,
    id: &str,
    world: Option<&str>,
) -> Result<(Instance, Identity), String> {
    let instance = Instance::load(dirs, id).await.map_err(err)?;
    if let Some(w) = world {
        files::world_dir(dirs, &instance, w).await.map_err(err)?;
    }
    // the client ID is only needed to refresh an expired Microsoft login
    let cid = client_id(dirs).await.ok();
    let identity = accounts::resolve(client, dirs, cid.as_deref()).await.map_err(err)?;
    Ok((instance, identity))
}

/// Starts the install/launch in the background and reports through the events
/// `status` and `progress` (both with the instance `id`). The active account plays.
/// Several instances can run at the same time.
#[tauri::command]
async fn play(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    world: Option<String>,
) -> Result<(), String> {
    if !state.active.lock().await.insert(id.clone()) {
        return Err("This instance is already running".into());
    }
    let dirs = state.dirs.clone();
    let client = state.client.clone();
    let (mut instance, identity) = match prepare_play(&dirs, &client, &id, world.as_deref()).await {
        Ok(v) => v,
        Err(e) => {
            state.active.lock().await.remove(&id);
            return Err(e);
        }
    };

    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let auth = match &identity {
            Identity::Online(a) => Auth::Online(a),
            Identity::Offline(name) => Auth::Offline(name),
        };
        let _ = app.emit("status", json!({ "id": id, "state": "installing" }));

        // launcher settings for this start: hooks, environment, window size, what to do with the launcher
        let ui = app.state::<UiState>();
        let doc = ui_settings::load(&ui.paths).settings;
        let launch = ui_settings::launch_options(&doc, &id);
        let on_launch = ui_settings::on_launch(&doc);
        let game_dir = instance.game_dir(&dirs);

        if !launch.pre.is_empty() {
            if let Err(e) = run_hook(&launch.pre, &game_dir, &launch, &id, &instance.name, &instance.mc_version).await {
                state.active.lock().await.remove(&id);
                let _ = app.emit(
                    "status",
                    json!({ "id": id, "state": "error", "message": format!("Pre-launch command failed: {e}") }),
                );
                return;
            }
        }
        // Settings > Instance sync: take over options, server list ... of the source instance before every start.
        // A failure never keeps the game from starting.
        if syncx::shared(&doc) || syncx::before_launch(&doc) {
            if let Err(e) = run_sync(&state, &doc, &id, false).await {
                eprintln!("instance sync: {e}");
            }
        }
        // the Nyx menu theme: a resource pack in the instance folder, switched on or off in options.txt
        if let Err(e) = ui_settings::apply_menu_theme(&game_dir, &doc, &id, &instance.mc_version) {
            eprintln!("menu theme: {e}");
        }
        if launch.override_window {
            // Minecraft reads these keys from options.txt, so no change to the launch code is needed
            let mut set: Vec<(&str, String)> = vec![("fullscreen", launch.fullscreen.to_string())];
            if !launch.fullscreen && launch.width >= 200 && launch.height >= 200 {
                set.push(("overrideWidth", launch.width.to_string()));
                set.push(("overrideHeight", launch.height.to_string()));
            }
            let file = game_dir.join("options.txt");
            let old = tokio::fs::read_to_string(&file).await.unwrap_or_default();
            let _ = std::fs::create_dir_all(&game_dir);
            let _ = tokio::fs::write(&file, ui_settings::patch_options_txt(&old, &set)).await;
        }

        let progress_app = app.clone();
        let progress_id = id.clone();
        let result = {
            let _install = state.install_lock.lock().await;
            let _env = EnvGuard::set(&launch.env);
            launch_instance(&client, &dirs, &mut instance, auth, world.as_deref(), move |done, total| {
                let _ = progress_app.emit(
                    "progress",
                    json!({ "id": progress_id, "done": done, "total": total }),
                );
            })
            .await
        };
        match result {
            Ok(mut child) => {
                let (stop_tx, stop_rx) = oneshot::channel::<()>();
                state.running.lock().await.insert(id.clone(), stop_tx);
                let _ = app.emit("status", json!({ "id": id, "state": "running" }));
                if on_launch != "keep" {
                    if let Some(w) = app.get_webview_window("main") {
                        let _ = if on_launch == "hide" { w.hide() } else { w.minimize() };
                    }
                }
                let started_at = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let session_world = world.clone();
                let started = std::time::Instant::now();
                let outcome = tokio::select! {
                    r = child.wait() => r.ok(),
                    _ = stop_rx => { let _ = child.kill().await; None }
                };
                let crashed = outcome.is_some_and(|s| !s.success());
                let code = outcome.and_then(|s| s.code());
                // Playtime. Reload first so settings changed in the meantime are not overwritten.
                if let Ok(mut fresh) = Instance::load(&dirs, &id).await {
                    fresh.played_secs += started.elapsed().as_secs();
                    fresh.last_played = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .ok();
                    let _ = fresh.save(&dirs).await;
                }
                let log_path = match Instance::load(&dirs, &id).await {
                    Ok(i) => i.game_dir(&dirs).join("logs").join("latest.log"),
                    Err(_) => std::path::PathBuf::new(),
                };
                let server = tokio::fs::read_to_string(&log_path).await.ok().and_then(|t| ui_settings::last_server_from_log(&t));
                ui_settings::record_session(&ui.paths, &id, started_at, started.elapsed().as_secs(), session_world.as_deref(), server.as_deref());
                let none_left = {
                    let mut running = state.running.lock().await;
                    running.remove(&id);
                    running.is_empty()
                };
                state.active.lock().await.remove(&id);
                if on_launch != "keep" && none_left {
                    if let Some(w) = app.get_webview_window("main") {
                        let _ = w.show();
                        let _ = w.unminimize();
                        let _ = w.set_focus();
                    }
                }
                let _ = app.emit(
                    "status",
                    json!({ "id": id, "state": "exited", "crashed": crashed, "code": code }),
                );
                // Settings > Instance sync > "When the game ends"; the settings are read again, they may have changed
                sync_after_exit(&state, &app, &ui_settings::load(&ui.paths).settings, &id).await;
                if !launch.post.is_empty() {
                    let _ = run_hook(&launch.post, &game_dir, &launch, &id, &instance.name, &instance.mc_version).await;
                }
            }
            Err(e) => {
                state.active.lock().await.remove(&id);
                let _ = app.emit(
                    "status",
                    json!({ "id": id, "state": "error", "message": err(e) }),
                );
            }
        }
    });
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// launcher settings, themes, backup, statistics
// ---------------------------------------------------------------------------------------------

/// The settings document (migrated and completed with defaults).
/// `existed` is false on the first start, `readOnly` when a newer Nyx wrote the file.
#[tauri::command]
fn load_ui_settings(ui: State<'_, UiState>) -> serde_json::Value {
    let _g = ui.write_lock.lock().unwrap_or_else(|e| e.into_inner());
    let l = ui_settings::load(&ui.paths);
    json!({ "settings": l.settings, "existed": l.existed, "readOnly": l.read_only, "notice": l.notice })
}

#[tauri::command]
fn save_ui_settings(ui: State<'_, UiState>, settings: serde_json::Value) -> Result<(), String> {
    let _g = ui.write_lock.lock().unwrap_or_else(|e| e.into_inner());
    ui_settings::save(&ui.paths, &settings)
}

#[tauri::command]
fn list_themes(ui: State<'_, UiState>) -> Vec<serde_json::Value> {
    ui_settings::list_themes(&ui.paths)
}

#[tauri::command]
fn save_theme(ui: State<'_, UiState>, theme: serde_json::Value) -> Result<serde_json::Value, String> {
    let _g = ui.write_lock.lock().unwrap_or_else(|e| e.into_inner());
    ui_settings::save_theme(&ui.paths, &theme)
}

#[tauri::command]
fn delete_theme(ui: State<'_, UiState>, id: String) -> Result<(), String> {
    let _g = ui.write_lock.lock().unwrap_or_else(|e| e.into_inner());
    ui_settings::delete_theme(&ui.paths, &id)
}

#[tauri::command]
fn import_theme(ui: State<'_, UiState>, path: String) -> Result<serde_json::Value, String> {
    let _g = ui.write_lock.lock().unwrap_or_else(|e| e.into_inner());
    ui_settings::import_theme(&ui.paths, std::path::Path::new(&path))
}

#[tauri::command]
fn export_theme(theme: serde_json::Value, path: String) -> Result<(), String> {
    ui_settings::export_theme(&theme, std::path::Path::new(&path))
}

/// Copies a background image into the settings folder. Returns the stored file name.
#[tauri::command]
fn import_background(ui: State<'_, UiState>, path: String) -> Result<String, String> {
    let _g = ui.write_lock.lock().unwrap_or_else(|e| e.into_inner());
    ui_settings::import_background(&ui.paths, std::path::Path::new(&path))
}

#[tauri::command]
fn get_background(ui: State<'_, UiState>, name: String) -> Result<String, String> {
    ui_settings::background_data_url(&ui.paths, &name)
}

/// Copies a custom sound into the settings folder. Returns the stored file name.
#[tauri::command]
fn import_sound(ui: State<'_, UiState>, path: String) -> Result<String, String> {
    let _g = ui.write_lock.lock().unwrap_or_else(|e| e.into_inner());
    ui_settings::import_sound(&ui.paths, std::path::Path::new(&path))
}

#[tauri::command]
fn get_sound(ui: State<'_, UiState>, name: String) -> Result<String, String> {
    ui_settings::sound_data_url(&ui.paths, &name)
}

/// Deletes stored sounds that are not in `keep`.
#[tauri::command]
fn prune_sounds(ui: State<'_, UiState>, keep: Vec<String>) {
    let _g = ui.write_lock.lock().unwrap_or_else(|e| e.into_inner());
    ui_settings::prune_sounds(&ui.paths, &keep);
}

/// Deletes stored background images except `keep`.
#[tauri::command]
fn prune_backgrounds(ui: State<'_, UiState>, keep: String) {
    let _g = ui.write_lock.lock().unwrap_or_else(|e| e.into_inner());
    ui_settings::prune_backgrounds(&ui.paths, &keep);
}

#[tauri::command]
fn export_backup(ui: State<'_, UiState>, settings: serde_json::Value, path: String) -> Result<(), String> {
    ui_settings::export_backup(&ui.paths, &settings, std::path::Path::new(&path))
}

#[tauri::command]
fn import_backup(ui: State<'_, UiState>, path: String) -> Result<serde_json::Value, String> {
    let _g = ui.write_lock.lock().unwrap_or_else(|e| e.into_inner());
    let r = ui_settings::import_backup(&ui.paths, std::path::Path::new(&path))?;
    Ok(json!({ "settings": r.settings, "themes": r.themes }))
}

/// All recorded play sessions: `[{ id, start, secs }]`.
#[tauri::command]
fn get_sessions(ui: State<'_, UiState>) -> serde_json::Value {
    ui_settings::load_sessions(&ui.paths)
}

/// Installed memory in MB, for the RAM sliders.
#[tauri::command]
fn system_memory_mb() -> u64 {
    let mut sys = sysinfo::System::new();
    sys.refresh_memory();
    sys.total_memory() / (1024 * 1024)
}

/// When the instance folders were created (unix seconds), where the file system knows it.
#[tauri::command]
async fn instance_created_times(state: State<'_, AppState>) -> Result<HashMap<String, u64>, String> {
    let mut out = HashMap::new();
    for i in Instance::list(&state.dirs).await.map_err(err)? {
        let dir = i.game_dir(&state.dirs);
        if let Ok(t) = std::fs::metadata(&dir).and_then(|m| m.created()) {
            if let Ok(d) = t.duration_since(std::time::UNIX_EPOCH) {
                out.insert(i.id.clone(), d.as_secs());
            }
        }
    }
    Ok(out)
}

/// A screenshot of the instance as a `data:` URL.
#[tauri::command]
async fn read_screenshot(state: State<'_, AppState>, id: String, name: String) -> Result<String, String> {
    if name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') {
        return Err("Invalid file name".into());
    }
    let ext = std::path::Path::new(&name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .unwrap_or_default();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        _ => return Err("This is not an image".into()),
    };
    let instance = Instance::load(&state.dirs, &id).await.map_err(err)?;
    let rel = format!("screenshots/{name}");
    let path = files::resolve(&state.dirs, &instance, &rel).map_err(err)?;
    let len = tokio::fs::metadata(&path).await.map_err(err)?.len();
    if len > 40 * 1024 * 1024 {
        return Err("The screenshot is too large".into());
    }
    let bytes = tokio::fs::read(&path).await.map_err(err)?;
    Ok(nyx_core::instance::data_url(mime, &bytes))
}

/// The access token of an online identity.
/// NOTE: this is the one place that depends on the field name inside `nyx_core`. If your session
/// type calls it differently (it is `mc_access_token` here), change it here.
fn online_token(identity: &Identity) -> Result<String, String> {
    match identity {
        Identity::Online(a) => Ok(a.mc_access_token.clone()),
        Identity::Offline(_) => Err("Changing the skin needs a Microsoft account".into()),
    }
}

/// The access token of the active Microsoft account.
async fn account_token(state: &AppState) -> Result<String, String> {
    let cid = client_id(&state.dirs).await.ok();
    let identity = accounts::resolve(&state.client, &state.dirs, cid.as_deref()).await.map_err(err)?;
    online_token(&identity)
}

/// Puts a skin on the active Microsoft account. `variant` is "classic" or "slim".
async fn upload_skin(state: &AppState, bytes: Vec<u8>, variant: &str) -> Result<(), String> {
    ui_settings::check_skin_png(&bytes)?;
    let variant = if variant == "slim" { "slim" } else { "classic" };
    let token = account_token(state).await?;
    let form = reqwest::multipart::Form::new().text("variant", variant).part(
        "file",
        reqwest::multipart::Part::bytes(bytes).file_name("skin.png").mime_str("image/png").map_err(err)?,
    );
    let res = state
        .client
        .post("https://api.minecraftservices.com/minecraft/profile/skins")
        .bearer_auth(token)
        .multipart(form)
        .timeout(std::time::Duration::from_secs(30))
        .send()
        .await
        .map_err(err)?;
    if res.status().is_success() {
        Ok(())
    } else {
        let code = res.status();
        let body = res.text().await.unwrap_or_default();
        Err(format!("Mojang refused the skin ({code}). {}", body.chars().take(200).collect::<String>()))
    }
}

/// Accepts raw base64 or a `data:...;base64,` URL.
fn decode_b64(data: &str) -> Result<Vec<u8>, String> {
    use base64::Engine as _;
    let raw = data.split_once(";base64,").map(|(_, d)| d).unwrap_or(data);
    base64::engine::general_purpose::STANDARD.decode(raw.trim()).map_err(|_| "The image data is damaged".to_string())
}

/// Every skin the user added, newest first, with the image as a `data:` URL.
#[tauri::command]
fn skins_list(ui: State<'_, UiState>) -> Vec<serde_json::Value> {
    ui_settings::skins_list(&ui.paths)
}

#[tauri::command]
fn skin_add_file(ui: State<'_, UiState>, path: String) -> Result<serde_json::Value, String> {
    let p = std::path::Path::new(&path);
    if p.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).as_deref() != Some("png") {
        return Err("Choose a PNG file".into());
    }
    if std::fs::metadata(p).map_err(err)?.len() > 1024 * 1024 {
        return Err("The skin file is too large".into());
    }
    let bytes = std::fs::read(p).map_err(err)?;
    let name = p.file_stem().and_then(|n| n.to_str()).unwrap_or("Skin").to_string();
    let _g = ui.write_lock.lock().unwrap_or_else(|e| e.into_inner());
    ui_settings::skin_add(&ui.paths, &bytes, &name, None, "upload")
}

/// For files that were dropped on the page (the page sends the bytes).
#[tauri::command]
fn skin_add_data(ui: State<'_, UiState>, data: String, name: String) -> Result<serde_json::Value, String> {
    let bytes = decode_b64(&data)?;
    let _g = ui.write_lock.lock().unwrap_or_else(|e| e.into_inner());
    ui_settings::skin_add(&ui.paths, &bytes, &name, None, "upload")
}

/// The skin that is on the account right now, so it shows up in "Your skins".
#[tauri::command]
fn skin_register_current(ui: State<'_, UiState>, data_url: String) -> Result<serde_json::Value, String> {
    let bytes = decode_b64(&data_url)?;
    let _g = ui.write_lock.lock().unwrap_or_else(|e| e.into_inner());
    let entry = ui_settings::skin_add(&ui.paths, &bytes, "Current skin", None, "current")?;
    if entry["existed"] == false {
        if let Some(id) = entry["id"].as_str() {
            ui_settings::skin_touch(&ui.paths, id);
        }
    }
    Ok(entry)
}

#[tauri::command]
fn skin_remove(ui: State<'_, UiState>, id: String) -> Result<(), String> {
    let _g = ui.write_lock.lock().unwrap_or_else(|e| e.into_inner());
    ui_settings::skin_remove(&ui.paths, &id)
}

#[tauri::command]
fn skin_update(ui: State<'_, UiState>, id: String, name: Option<String>, variant: Option<String>) -> Result<serde_json::Value, String> {
    let _g = ui.write_lock.lock().unwrap_or_else(|e| e.into_inner());
    ui_settings::skin_update(&ui.paths, &id, name.as_deref(), variant.as_deref())
}

/// Puts a skin from the library on the account.
#[tauri::command]
async fn skin_apply(state: State<'_, AppState>, ui: State<'_, UiState>, id: String) -> Result<(), String> {
    let (bytes, variant) = ui_settings::skin_bytes(&ui.paths, &id)?;
    upload_skin(&state, bytes, &variant).await?;
    let _g = ui.write_lock.lock().unwrap_or_else(|e| e.into_inner());
    ui_settings::skin_touch(&ui.paths, &id);
    Ok(())
}

/// Puts one of the bundled default skins on the account (they are not stored in the library).
#[tauri::command]
async fn skin_apply_data(state: State<'_, AppState>, data: String, variant: String) -> Result<(), String> {
    upload_skin(&state, decode_b64(&data)?, &variant).await
}

/// Looks up a player by name and stores their skin in the library.
#[tauri::command]
async fn skin_steal(state: State<'_, AppState>, ui: State<'_, UiState>, name: String) -> Result<serde_json::Value, String> {
    let name = name.trim().to_string();
    if !ui_settings::valid_player_name(&name) {
        return Err("A player name has 1 to 16 letters, digits or underscores".into());
    }
    let timeout = std::time::Duration::from_secs(15);
    let get = |url: String| {
        let req = state.client.get(url).timeout(timeout);
        async move {
            let res = req.send().await.map_err(err)?;
            match res.status().as_u16() {
                200 => res.bytes().await.map(|b| b.to_vec()).map_err(err),
                204 | 404 => Err("No player with that name was found".to_string()),
                429 => Err("Mojang is limiting requests right now. Try again in a minute.".to_string()),
                code => Err(format!("Mojang answered with an error ({code})")),
            }
        }
    };
    let found: serde_json::Value =
        serde_json::from_slice(&get(format!("https://api.mojang.com/users/profiles/minecraft/{name}")).await?).map_err(err)?;
    let uuid = found["id"].as_str().unwrap_or("").to_string();
    if uuid.len() != 32 || !uuid.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("Mojang returned an unexpected answer".into());
    }
    let real_name = found["name"].as_str().unwrap_or(&name).to_string();
    let profile: serde_json::Value =
        serde_json::from_slice(&get(format!("https://sessionserver.mojang.com/session/minecraft/profile/{uuid}")).await?).map_err(err)?;
    let (url, slim) = ui_settings::parse_texture_profile(&profile)?;
    let png = get(url).await?;
    if png.len() > 1024 * 1024 {
        return Err("The skin file is too large".into());
    }
    let _g = ui.write_lock.lock().unwrap_or_else(|e| e.into_inner());
    ui_settings::skin_add(&ui.paths, &png, &real_name, Some(if slim { "slim" } else { "classic" }), "stolen")
}

// ---------------------------------------------------------------------------------------------
// capes
// ---------------------------------------------------------------------------------------------

fn png_data_url(bytes: &[u8]) -> String {
    use base64::Engine as _;
    format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// The capes the active Microsoft account owns, with their pictures.
/// Returns `{ capes: [{ id, alias, active, image }] }`.
#[tauri::command]
async fn capes_owned(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    let token = account_token(&state).await?;
    let timeout = std::time::Duration::from_secs(15);
    let res = state
        .client
        .get("https://api.minecraftservices.com/minecraft/profile")
        .bearer_auth(&token)
        .timeout(timeout)
        .send()
        .await
        .map_err(err)?;
    match res.status().as_u16() {
        200 => {}
        401 | 403 => return Err("Sign in again to load your capes".into()),
        429 => return Err("Mojang is limiting requests right now. Try again in a minute.".into()),
        code => return Err(format!("Mojang answered with an error ({code})")),
    }
    let profile: serde_json::Value = serde_json::from_slice(&res.bytes().await.map_err(err)?).map_err(err)?;
    let mut out = Vec::new();
    for c in ui_settings::parse_owned_capes(&profile) {
        let url = c["url"].as_str().unwrap_or("").to_string();
        let res = match state.client.get(&url).timeout(timeout).send().await {
            Ok(r) if r.status().is_success() => r,
            _ => continue, // one broken picture should not hide the other capes
        };
        let bytes = res.bytes().await.map_err(err)?;
        if bytes.len() > 512 * 1024 {
            continue;
        }
        out.push(json!({ "id": c["id"], "alias": c["alias"], "active": c["active"], "image": png_data_url(&bytes) }));
    }
    Ok(json!({ "capes": out }))
}

/// Shows one of the owned capes (`Some(id)`) or none (`None`).
#[tauri::command]
async fn cape_set_active(state: State<'_, AppState>, id: Option<String>) -> Result<(), String> {
    let token = account_token(&state).await?;
    let url = "https://api.minecraftservices.com/minecraft/profile/capes/active";
    let timeout = std::time::Duration::from_secs(15);
    let req = match &id {
        Some(id) => {
            if !ui_settings::valid_cape_id(id) {
                return Err("Invalid cape".into());
            }
            state
                .client
                .put(url)
                .header("Content-Type", "application/json")
                .body(format!("{{\"capeId\":\"{id}\"}}"))
        }
        None => state.client.delete(url),
    };
    let res = req.bearer_auth(token).timeout(timeout).send().await.map_err(err)?;
    if res.status().is_success() {
        Ok(())
    } else {
        let code = res.status();
        let body = res.text().await.unwrap_or_default();
        Err(format!("Mojang refused the change ({code}). {}", body.chars().take(200).collect::<String>()))
    }
}

/// The custom capes of the local library.
#[tauri::command]
fn capes_list(ui: State<'_, UiState>) -> Vec<serde_json::Value> {
    ui_settings::capes_list(&ui.paths)
}

#[tauri::command]
fn cape_add_file(ui: State<'_, UiState>, path: String) -> Result<serde_json::Value, String> {
    let p = std::path::Path::new(&path);
    if p.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).as_deref() != Some("png") {
        return Err("Choose a PNG file".into());
    }
    if std::fs::metadata(p).map_err(err)?.len() > 512 * 1024 {
        return Err("The cape file is too large".into());
    }
    let bytes = std::fs::read(p).map_err(err)?;
    let name = p.file_stem().and_then(|n| n.to_str()).unwrap_or("Cape").to_string();
    let _g = ui.write_lock.lock().unwrap_or_else(|e| e.into_inner());
    ui_settings::cape_add(&ui.paths, &bytes, &name, None)
}

/// Dropped files and drawings from the editor: the page sends the bytes.
/// `replace` is the id of the cape that is being edited.
#[tauri::command]
fn cape_add_data(ui: State<'_, UiState>, data: String, name: String, replace: Option<String>) -> Result<serde_json::Value, String> {
    let bytes = decode_b64(&data)?;
    let _g = ui.write_lock.lock().unwrap_or_else(|e| e.into_inner());
    ui_settings::cape_add(&ui.paths, &bytes, &name, replace.as_deref())
}

#[tauri::command]
fn cape_remove(ui: State<'_, UiState>, id: String) -> Result<(), String> {
    let _g = ui.write_lock.lock().unwrap_or_else(|e| e.into_inner());
    ui_settings::cape_remove(&ui.paths, &id)
}

#[tauri::command]
fn cape_rename(ui: State<'_, UiState>, id: String, name: String) -> Result<serde_json::Value, String> {
    let _g = ui.write_lock.lock().unwrap_or_else(|e| e.into_inner());
    ui_settings::cape_rename(&ui.paths, &id, &name)
}

/// The active Microsoft account with a valid Minecraft token (refreshes it when needed).
async fn nyx_account(state: &AppState) -> Result<nyx_core::auth::Account, String> {
    let cid = client_id(&state.dirs).await.ok();
    match accounts::resolve(&state.client, &state.dirs, cid.as_deref()).await.map_err(err)? {
        Identity::Online(account) => Ok(account),
        Identity::Offline(_) => Err("Uploading a cape needs a Microsoft account".into()),
    }
}

/// Uploads one of the custom capes as your cape for the Nyx mod.
#[tauri::command]
async fn cape_upload_nyx(state: State<'_, AppState>, ui: State<'_, UiState>, id: String) -> Result<(), String> {
    let png = ui_settings::cape_bytes(&ui.paths, &id)?;
    let account = nyx_account(&state).await?;
    nyx_core::nyx_capes::upload(&state.client, &account, &png).await.map_err(err)
}

/// Removes your cape from the Nyx cape server.
#[tauri::command]
async fn cape_remove_nyx(state: State<'_, AppState>) -> Result<(), String> {
    let account = nyx_account(&state).await?;
    nyx_core::nyx_capes::remove(&state.client, &account).await.map_err(err)
}

/// Nyx-Mod status for the question after a launcher update and for the settings page.
#[tauri::command]
async fn nyx_mod_status(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    let settings = Settings::load(&state.dirs).await;
    let version = nyx_core::nyx_mod::bundled_version();
    Ok(json!({
        "version": version,
        "auto": settings.nyx_mod_auto_add,
        "ask": settings.nyx_mod_seen != version,
    }))
}

/// Answer to the question after an update. The question is not asked again for this version.
/// `add` puts Nyx-Mod into all Fabric instances now.
#[tauri::command]
async fn nyx_mod_answer(state: State<'_, AppState>, add: bool) -> Result<serde_json::Value, String> {
    let mut settings = Settings::load(&state.dirs).await;
    settings.nyx_mod_seen = nyx_core::nyx_mod::bundled_version();
    settings.save(&state.dirs).await.map_err(err)?;
    if !add {
        return Ok(json!({ "added": [], "skipped": [], "failed": [] }));
    }
    let report = nyx_core::nyx_mod::add_to_all(&state.client, &state.dirs).await.map_err(err)?;
    Ok(json!(report))
}

/// Switches the automatic adding for new Fabric instances on or off.
#[tauri::command]
async fn nyx_mod_set_auto(state: State<'_, AppState>, enabled: bool) -> Result<(), String> {
    let mut settings = Settings::load(&state.dirs).await;
    settings.nyx_mod_auto_add = enabled;
    settings.save(&state.dirs).await.map_err(err)
}

/// Settings button: puts Nyx-Mod into all Fabric instances now.
#[tauri::command]
async fn nyx_mod_add_all(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    let report = nyx_core::nyx_mod::add_to_all(&state.client, &state.dirs).await.map_err(err)?;
    Ok(json!(report))
}

/// Saves a custom cape as a PNG file, for mods that load their own capes.
#[tauri::command]
fn cape_export(ui: State<'_, UiState>, id: String, path: String) -> Result<(), String> {
    let bytes = ui_settings::cape_bytes(&ui.paths, &id)?;
    let p = std::path::Path::new(&path);
    if p.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).as_deref() != Some("png") {
        return Err("The file name must end in .png".into());
    }
    ui_settings::write_atomic(p, &bytes)
}

// ---------------------------------------------------------------------------------------------
// local servers (see servers.rs)
// ---------------------------------------------------------------------------------------------

type Srv<'a> = State<'a, Arc<Servers>>;

#[tauri::command]
fn server_software() -> serde_json::Value {
    Servers::software()
}

#[tauri::command]
async fn server_versions(srv: Srv<'_>, software: String) -> Result<Vec<String>, String> {
    srv.versions(&software).await
}

#[tauri::command]
async fn server_list(srv: Srv<'_>) -> Result<Vec<serde_json::Value>, String> {
    Ok(srv.list())
}

#[tauri::command]
async fn server_get(srv: Srv<'_>, id: String) -> Result<serde_json::Value, String> {
    srv.get(&id)
}

#[tauri::command]
async fn server_create(srv: Srv<'_>, name: String, software: String, mc_version: String, memory_mb: u32) -> Result<serde_json::Value, String> {
    let srv = srv.inner().clone();
    srv.create(&name, &software, &mc_version, memory_mb).await
}

#[tauri::command]
async fn server_modpack_search(srv: Srv<'_>, query: String, offset: u32) -> Result<serde_json::Value, String> {
    srv.modpack_search(&query, offset).await
}

/// Creates a server from a Modrinth modpack. Progress comes as `server-progress` events.
#[tauri::command]
async fn server_create_modpack(srv: Srv<'_>, project_id: String, name: String, memory_mb: u32) -> Result<serde_json::Value, String> {
    let srv = srv.inner().clone();
    srv.create_from_modpack(&name, &project_id, memory_mb).await
}

/// Creates a server from an instance of the launcher (its mods and config, optionally one of its worlds).
#[tauri::command]
async fn server_create_from_instance(
    state: State<'_, AppState>,
    srv: Srv<'_>,
    instance_id: String,
    name: String,
    memory_mb: u32,
    world: Option<String>,
) -> Result<serde_json::Value, String> {
    if state.active.lock().await.contains(&instance_id) {
        return Err("Stop the instance first, its files are in use".into());
    }
    let instance = Instance::load(&state.dirs, &instance_id).await.map_err(err)?;
    let label = instance.loader.label().to_lowercase();
    let software = if label.contains("neoforge") {
        "neoforge"
    } else if label.contains("forge") {
        "forge"
    } else if label.contains("fabric") {
        "fabric"
    } else if label.contains("quilt") {
        return Err("Quilt does not work on Nyx servers. Use an instance with Fabric, Forge or NeoForge.".into());
    } else {
        "vanilla"
    };
    let game_dir = instance.game_dir(&state.dirs);
    let srv = srv.inner().clone();
    srv.create_from_instance(&name, game_dir, software, &instance.mc_version, memory_mb, world).await
}

#[tauri::command]
async fn server_change_version(srv: Srv<'_>, id: String, mc_version: String) -> Result<serde_json::Value, String> {
    let srv = srv.inner().clone();
    srv.change_version(&id, &mc_version).await
}

#[tauri::command]
async fn server_update(
    srv: Srv<'_>,
    id: String,
    name: Option<String>,
    memory_mb: Option<u32>,
    java_path: Option<String>,
    extra_args: Option<String>,
) -> Result<serde_json::Value, String> {
    srv.update(&id, name, memory_mb, java_path, extra_args)
}

#[tauri::command]
async fn server_delete(srv: Srv<'_>, id: String) -> Result<(), String> {
    srv.delete(&id)
}

#[tauri::command]
async fn server_start(srv: Srv<'_>, id: String) -> Result<(), String> {
    let srv = srv.inner().clone();
    srv.start(&id)
}

#[tauri::command]
async fn server_stop(srv: Srv<'_>, id: String) -> Result<(), String> {
    let srv = srv.inner().clone();
    srv.stop(&id)
}

#[tauri::command]
async fn server_kill(srv: Srv<'_>, id: String) -> Result<(), String> {
    srv.kill(&id)
}

#[tauri::command]
async fn server_command(srv: Srv<'_>, id: String, line: String) -> Result<(), String> {
    srv.send(&id, &line)
}

#[tauri::command]
async fn server_console(srv: Srv<'_>, id: String) -> Result<Vec<String>, String> {
    Ok(srv.console(&id))
}

#[tauri::command]
async fn server_eula(srv: Srv<'_>, id: String, accept: bool) -> Result<(), String> {
    srv.set_eula(&id, accept)
}

#[tauri::command]
async fn server_properties(srv: Srv<'_>, id: String) -> Result<serde_json::Value, String> {
    srv.get_properties(&id)
}

#[tauri::command]
async fn server_set_properties(srv: Srv<'_>, id: String, values: HashMap<String, String>) -> Result<(), String> {
    srv.set_properties(&id, values.into_iter().collect())
}

#[tauri::command]
async fn server_backup_now(srv: Srv<'_>, id: String) -> Result<serde_json::Value, String> {
    let srv = srv.inner().clone();
    srv.backup_now(&id, "manual").await
}

#[tauri::command]
async fn server_backups(srv: Srv<'_>, id: String) -> Result<Vec<serde_json::Value>, String> {
    srv.backups(&id)
}

#[tauri::command]
async fn server_backup_delete(srv: Srv<'_>, id: String, name: String) -> Result<(), String> {
    srv.backup_delete(&id, &name)
}

#[tauri::command]
async fn server_backup_restore(srv: Srv<'_>, id: String, name: String) -> Result<(), String> {
    let srv = srv.inner().clone();
    srv.backup_restore(&id, &name).await
}

/// Backup and restart settings of a server (only the keys that are given).
#[tauri::command]
async fn server_set_backup(srv: Srv<'_>, id: String, values: serde_json::Value) -> Result<serde_json::Value, String> {
    srv.set_backup(&id, &values)
}

/// Stops the server, backs up the world (if switched on) and starts it again.
#[tauri::command]
async fn server_restart(srv: Srv<'_>, id: String) -> Result<(), String> {
    let srv = srv.inner().clone();
    srv.restart(&id, false)
}

/// The window tells the time zone (minutes east of UTC): schedules use the local time.
#[tauri::command]
fn server_timezone(srv: Srv<'_>, minutes: i32) {
    srv.set_timezone(minutes);
}

#[tauri::command]
async fn server_open_folder(srv: Srv<'_>, id: String, sub: Option<String>) -> Result<(), String> {
    let mut dir = srv.data_dir(&id)?;
    // only the folders the page offers, never a free path
    if let Some(sub) = sub.as_deref().filter(|s| !s.is_empty()) {
        if !["plugins", "mods", "world", "logs", "backups"].contains(&sub) {
            return Err("Unknown folder".into());
        }
        // the backups are next to the server folder, not inside it
        dir = if sub == "backups" { srv.backups_path(&id)? } else { dir.join(sub) };
    }
    std::fs::create_dir_all(&dir).map_err(err)?;
    open_with_system(dir.as_os_str())?;
    Ok(())
}

#[tauri::command]
async fn server_content_search(srv: Srv<'_>, id: String, query: String, offset: u32, any_version: Option<bool>) -> Result<serde_json::Value, String> {
    srv.content_search(&id, &query, offset, any_version.unwrap_or(false)).await
}

#[tauri::command]
async fn server_content_install(srv: Srv<'_>, id: String, project_id: String, any_version: Option<bool>) -> Result<Vec<serde_json::Value>, String> {
    srv.content_install(&id, &project_id, any_version.unwrap_or(false)).await
}

#[tauri::command]
async fn server_content_list(srv: Srv<'_>, id: String) -> Result<Vec<serde_json::Value>, String> {
    srv.content_list(&id)
}

#[tauri::command]
async fn server_content_remove(srv: Srv<'_>, id: String, file: String) -> Result<(), String> {
    srv.content_remove(&id, &file).await
}

#[tauri::command]
async fn server_content_updates(srv: Srv<'_>, id: String) -> Result<Vec<serde_json::Value>, String> {
    srv.content_updates(&id).await
}

#[tauri::command]
fn server_local_ip() -> Option<String> {
    Servers::local_ip()
}

fn main() {
    let state = AppState {
        dirs: Dirs::default_root().expect("could not find the home directory"),
        client: http_client().expect("could not create the HTTP client"),
        mods_lock: tokio::sync::Mutex::new(()),
        running: tokio::sync::Mutex::new(HashMap::new()),
        active: tokio::sync::Mutex::new(HashSet::new()),
        install_lock: tokio::sync::Mutex::new(()),
    };
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .manage(state)
        .setup(|app| {
            let root = app.path().app_config_dir().map_err(|e| e.to_string())?;
            let _ = SYNC_STORE.set(root.join("sync-store"));
            app.manage(UiState { paths: ui_settings::Paths::new(root), write_lock: std::sync::Mutex::new(()) });
            // local servers live in the local (not the roaming) app data folder: worlds can get big
            let servers_root = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
            let handle = app.handle().clone();
            let emit: servers::Emit = Arc::new(move |event, payload| {
                let _ = handle.emit(event, payload);
            });
            let client = app.state::<AppState>().client.clone();
            let servers = Servers::new(servers_root, client, emit);
            app.manage(servers.clone());
            // scheduled restarts and automatic backups of running servers
            tauri::async_runtime::spawn(async move {
                loop {
                    tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                    servers.tick().await;
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_instances,
            create_instance,
            delete_instance,
            release_versions,
            list_accounts,
            add_offline_account,
            set_active_account,
            remove_account,
            login,
            discover_search,
            discover_search_ex,
            search_mods_ex,
            modrinth_tags,
            get_skin,
            detect_launchers,
            import_external,
            check_modpack_update,
            mod_profiles,
            mod_profile_save,
            mod_profile_apply,
            mod_profile_delete,
            modpack_changes,
            update_modpack,
            play,
            stop,
            get_instance,
            update_instance_settings,
            open_folder,
            rename_instance,
            read_log,
            export_diagnostics,
            search_mods,
            list_mods,
            install_mod,
            toggle_mod,
            remove_mod,
            check_updates,
            list_versions,
            set_version,
            list_worlds,
            search_modpacks,
            import_modpack,
            install_modpack,
            get_settings,
            get_client_info,
            save_client_id,
            open_url,
            save_settings,
            duplicate_instance,
            import_preview,
            import_from_instance,
            import_preview_external,
            import_from_external,
            sync_instance,
            sync_preview,
            sync_snapshots,
            sync_undo,
            bedrock_state,
            bedrock_create,
            bedrock_rename,
            bedrock_delete,
            bedrock_duplicate,
            bedrock_play,
            bedrock_restore,
            bedrock_details,
            bedrock_open_folder,
            bedrock_import_file,
            loader_versions,
            change_installation,
            get_icons,
            set_icon,
            clear_icon,
            list_world_infos,
            open_world_folder,
            list_files,
            delete_file,
            open_path,
            add_files,
            export_mrpack,
            load_ui_settings,
            save_ui_settings,
            list_themes,
            save_theme,
            delete_theme,
            import_theme,
            export_theme,
            import_background,
            import_sound,
            get_sound,
            prune_sounds,
            get_background,
            prune_backgrounds,
            export_backup,
            import_backup,
            get_sessions,
            system_memory_mb,
            instance_created_times,
            read_screenshot,
            skins_list,
            skin_add_file,
            skin_add_data,
            skin_register_current,
            skin_remove,
            skin_update,
            skin_apply,
            skin_apply_data,
            skin_steal,
            search_mods_page,
            search_modpacks_page,
            capes_owned,
            cape_set_active,
            capes_list,
            cape_add_file,
            cape_add_data,
            cape_remove,
            cape_rename,
            cape_export,
            cape_upload_nyx,
            cape_remove_nyx,
            nyx_mod_status,
            nyx_mod_answer,
            nyx_mod_set_auto,
            nyx_mod_add_all,
            server_software,
            server_versions,
            server_list,
            server_get,
            server_create,
            server_modpack_search,
            server_create_modpack,
            server_create_from_instance,
            server_change_version,
            server_update,
            server_delete,
            server_start,
            server_stop,
            server_kill,
            server_command,
            server_console,
            server_eula,
            server_properties,
            server_set_properties,
            server_open_folder,
            server_backup_now,
            server_backups,
            server_backup_delete,
            server_backup_restore,
            server_set_backup,
            server_restart,
            server_timezone,
            server_local_ip,
            server_content_search,
            server_content_install,
            server_content_list,
            server_content_remove,
            server_content_updates
        ])
        .build(tauri::generate_context!())
        .expect("error while building Nyx")
        .run(|app, event| {
            // running servers save their world and stop before Nyx is gone
            if let tauri::RunEvent::Exit = event {
                if let Some(srv) = app.try_state::<Arc<Servers>>() {
                    let srv = srv.inner().clone();
                    tauri::async_runtime::block_on(srv.shutdown_all(std::time::Duration::from_secs(30)));
                }
            }
        });
}
