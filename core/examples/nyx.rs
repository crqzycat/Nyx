use anyhow::{bail, Context, Result};
use nyx_core::{
    auth::ensure_account,
    fabric, http_client,
    instance::{launch_instance, Auth, Instance, Loader},
    manifest::fetch_manifest,
    paths::Dirs,
};

const USAGE: &str = "\
Nyx dev CLI

  versions                           show the newest releases
  create <name> <version> [fabric]   create an instance
  list                               list instances
  delete <id>                        delete an instance (worlds and mods too)
  play <id> [player name]            launch; with a player name offline,
                                     without it online (needs NYX_CLIENT_ID)";

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let cmd = args.next().unwrap_or_default();
    let client = http_client()?;
    let dirs = Dirs::default_root()?;

    match cmd.as_str() {
        "versions" => {
            let manifest = fetch_manifest(&client).await?;
            println!("latest release: {}", manifest.latest.release);
            for v in manifest.versions.iter().filter(|v| v.kind == "release").take(10) {
                println!("{}", v.id);
            }
        }
        "create" => {
            let name = args.next().context("missing name")?;
            let version = args.next().context("missing version")?;
            let loader = if args.next().as_deref() == Some("fabric") {
                Loader::Fabric
            } else {
                Loader::Vanilla
            };
            let manifest = fetch_manifest(&client).await?;
            if manifest.find(&version).is_none() {
                bail!("unknown Minecraft version {version}");
            }
            if loader == Loader::Fabric
                && !fabric::supported_game_versions(&client).await?.contains(&version)
            {
                bail!("Fabric does not support Minecraft {version}");
            }
            let instance = Instance::create(&dirs, &name, &version, loader).await?;
            println!("created '{}' (id: {})", instance.name, instance.id);
        }
        "list" => {
            for i in Instance::list(&dirs).await? {
                let loader = match (i.loader, &i.loader_version) {
                    (Loader::Fabric, Some(v)) => format!("fabric {v}"),
                    (Loader::Fabric, None) => "fabric".to_string(),
                    (Loader::Vanilla, _) => "vanilla".to_string(),
                };
                println!("{:<20} {:<24} {} / {}", i.id, i.name, i.mc_version, loader);
            }
        }
        "delete" => {
            let id = args.next().context("missing id")?;
            Instance::delete(&dirs, &id).await?;
            println!("deleted {id}");
        }
        "play" => {
            let id = args.next().context("missing id")?;
            let mut instance = Instance::load(&dirs, &id).await?;

            let player = args.next();
            let account;
            let auth = match &player {
                Some(name) => Auth::Offline(name),
                None => {
                    let client_id = std::env::var("NYX_CLIENT_ID")
                        .context("set NYX_CLIENT_ID for online play, or pass a player name for offline")?;
                    account = ensure_account(&client, &client_id, &dirs.account_file(), |dc| {
                        println!("Open {} and enter the code: {}", dc.verification_uri, dc.user_code);
                    })
                    .await?;
                    println!("logged in as {}", account.name);
                    Auth::Online(&account)
                }
            };

            let mut child = launch_instance(&client, &dirs, &mut instance, auth, None, |done, total| {
                if done % 200 == 0 || done == total {
                    println!("downloaded {done}/{total}");
                }
            })
            .await?;
            println!("started {}", instance.name);
            println!("game exited: {}", child.wait().await?);
        }
        _ => println!("{USAGE}"),
    }
    Ok(())
}
