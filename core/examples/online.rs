use anyhow::Context;
use nyx_core::{
    auth::{login_with_device_code, refresh_account, Account},
    http_client,
    install::install_version,
    java::ensure_java,
    launch::{prepare_launch, spawn_game, LaunchOptions},
    manifest::fetch_manifest,
    paths::Dirs,
    rules::Os,
    version::load_version,
};

async fn fresh_login(client: &reqwest::Client, client_id: &str) -> anyhow::Result<Account> {
    login_with_device_code(client, client_id, |dc| {
        println!("Open {} and enter the code: {}", dc.verification_uri, dc.user_code);
    })
    .await
}

/// Usage (PowerShell): $env:NYX_CLIENT_ID="<azure client id>"
///   cargo run -p nyx-core --example online -- [version]
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let client_id = std::env::var("NYX_CLIENT_ID").context("set the NYX_CLIENT_ID environment variable")?;
    let client = http_client()?;
    let dirs = Dirs::default_root()?;
    let account_path = dirs.account_file();

    let account = match Account::load(&account_path).await? {
        Some(acc) if acc.token_valid() => acc,
        Some(acc) => match refresh_account(&client, &client_id, &acc).await {
            Ok(fresh) => fresh,
            Err(e) => {
                println!("refresh failed ({e:#}), logging in again");
                fresh_login(&client, &client_id).await?
            }
        },
        None => fresh_login(&client, &client_id).await?,
    };
    account.save(&account_path).await?;
    println!("logged in as {} ({})", account.name, account.uuid);

    let manifest = fetch_manifest(&client).await?;
    let id = std::env::args().nth(1).unwrap_or_else(|| manifest.latest.release.clone());
    let entry = manifest.find(&id).with_context(|| format!("unknown version {id}"))?;

    let os = Os::current();
    let v = load_version(&client, &dirs, entry).await?;
    let installed = install_version(&client, &dirs, &v, &os, |done, total| {
        if done % 200 == 0 || done == total {
            println!("downloaded {done}/{total}");
        }
    })
    .await?;

    let major = v.java_version.as_ref().map(|j| j.major_version).unwrap_or(8);
    let java = ensure_java(&client, &dirs, major, &os).await?;

    let game_dir = dirs.root.join("instances").join(&id);
    let opts = LaunchOptions::online(java, game_dir, &account);
    let cmd = prepare_launch(&v, &installed, &dirs, &opts, &os).await?;

    println!("starting Minecraft {id}");
    let status = spawn_game(&cmd)?.wait().await?;
    println!("game exited: {status}");
    Ok(())
}
