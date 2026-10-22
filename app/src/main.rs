#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use nyx_core::{
    auth::{ensure_account, Account},
    fabric, http_client,
    instance::{launch_instance, Auth, Instance, Loader},
    manifest::fetch_manifest,
    paths::Dirs,
};
use serde_json::json;
use tauri::{AppHandle, Emitter, State};

struct AppState {
    dirs: Dirs,
    client: reqwest::Client,
}

fn err(e: impl std::fmt::Display) -> String {
    format!("{e:#}")
}

fn client_id() -> Result<String, String> {
    std::env::var("NYX_CLIENT_ID").map_err(|_| "NYX_CLIENT_ID is not set".to_string())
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
    let loader = if loader == "fabric" { Loader::Fabric } else { Loader::Vanilla };
    if loader == Loader::Fabric {
        let supported = fabric::supported_game_versions(&state.client).await.map_err(err)?;
        if !supported.contains(&mc_version) {
            return Err(format!("Fabric does not support Minecraft {mc_version}"));
        }
    }
    Instance::create(&state.dirs, name.trim(), &mc_version, loader).await.map_err(err)
}

#[tauri::command]
async fn delete_instance(state: State<'_, AppState>, id: String) -> Result<(), String> {
    Instance::delete(&state.dirs, &id).await.map_err(err)
}

#[tauri::command]
async fn release_versions(
    state: State<'_, AppState>,
    loader: String,
) -> Result<Vec<String>, String> {
    let manifest = fetch_manifest(&state.client).await.map_err(err)?;
    // For Fabric only offer versions it actually supports
    let supported = if loader == "fabric" {
        Some(fabric::supported_game_versions(&state.client).await.map_err(err)?)
    } else {
        None
    };
    Ok(manifest
        .versions
        .into_iter()
        .filter(|v| v.kind == "release")
        .filter(|v| supported.as_ref().map_or(true, |s| s.contains(&v.id)))
        .map(|v| v.id)
        .collect())
}

/// Name of the saved Microsoft account, if there is one.
#[tauri::command]
async fn account(state: State<'_, AppState>) -> Result<Option<String>, String> {
    let acc = Account::load(&state.dirs.account_file()).await.map_err(err)?;
    Ok(acc.map(|a| a.name))
}

#[tauri::command]
async fn login(app: AppHandle, state: State<'_, AppState>) -> Result<String, String> {
    let acc = ensure_account(&state.client, &client_id()?, &state.dirs.account_file(), |dc| {
        let _ = app.emit(
            "login-code",
            json!({ "url": dc.verification_uri, "code": dc.user_code }),
        );
    })
    .await
    .map_err(err)?;
    Ok(acc.name)
}

/// Starts the install/launch in the background and reports through the events
/// `status`, `progress` and `login-code`.
#[tauri::command]
async fn play(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    player: String,
    online: bool,
) -> Result<(), String> {
    let dirs = state.dirs.clone();
    let client = state.client.clone();
    let mut instance = Instance::load(&dirs, &id).await.map_err(err)?;

    let account = if online {
        let login_app = app.clone();
        let acc = ensure_account(&client, &client_id()?, &dirs.account_file(), move |dc| {
            let _ = login_app.emit(
                "login-code",
                json!({ "url": dc.verification_uri, "code": dc.user_code }),
            );
        })
        .await
        .map_err(err)?;
        Some(acc)
    } else {
        None
    };

    tauri::async_runtime::spawn(async move {
        let auth = match &account {
            Some(a) => Auth::Online(a),
            None => Auth::Offline(&player),
        };
        let _ = app.emit("status", json!({ "state": "installing" }));
        let progress_app = app.clone();
        let result = launch_instance(&client, &dirs, &mut instance, auth, move |done, total| {
            let _ = progress_app.emit("progress", json!({ "done": done, "total": total }));
        })
        .await;
        match result {
            Ok(mut child) => {
                let _ = app.emit("status", json!({ "state": "running" }));
                let _ = child.wait().await;
                let _ = app.emit("status", json!({ "state": "exited" }));
            }
            Err(e) => {
                let _ = app.emit("status", json!({ "state": "error", "message": err(e) }));
            }
        }
    });
    Ok(())
}

fn main() {
    let state = AppState {
        dirs: Dirs::default_root().expect("could not find the home directory"),
        client: http_client().expect("could not create the HTTP client"),
    };
    tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            list_instances,
            create_instance,
            delete_instance,
            release_versions,
            account,
            login,
            play
        ])
        .run(tauri::generate_context!())
        .expect("error while running Nyx");
}
