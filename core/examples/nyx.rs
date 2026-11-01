use anyhow::{bail, Context, Result};
use nyx_core::{
    accounts::{self, Identity},
    http_client,
    instance::{launch_instance, Auth, Instance, Loader},
    loaders,
    manifest::fetch_manifest,
    paths::Dirs,
};

const USAGE: &str = "\
Nyx dev CLI

  versions                           show the newest releases
  create <name> <version> [loader]   create an instance (loader: fabric, quilt, forge, neoforge)
  list                               list instances
  delete <id>                        delete an instance (worlds and mods too)
  play <id> [player name]            launch with the active account,
                                     or offline with the given name";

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
            let loader = Loader::parse(&args.next().unwrap_or_default());
            let manifest = fetch_manifest(&client).await?;
            if manifest.find(&version).is_none() {
                bail!("unknown Minecraft version {version}");
            }
            if let Some(supported) = loaders::supported_game_versions(&client, loader).await? {
                if !supported.contains(&version) {
                    bail!("{} does not support Minecraft {version}", loader.label());
                }
            }
            let instance = Instance::create(&dirs, &name, &version, loader).await?;
            println!("created '{}' (id: {})", instance.name, instance.id);
        }
        "list" => {
            for i in Instance::list(&dirs).await? {
                let loader = match &i.loader_version {
                    Some(v) => format!("{} {v}", i.loader.label()),
                    None => i.loader.label().to_string(),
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

            // the active account of the launcher plays, or an offline name given here
            let identity = match args.next() {
                Some(name) => Identity::Offline(name),
                None => {
                    let client_id = nyx_core::config::built_in_client_id()
                        .map(str::to_string)
                        .or_else(|| std::env::var("NYX_CLIENT_ID").ok());
                    accounts::resolve(&client, &dirs, client_id.as_deref()).await?
                }
            };
            let account;
            let auth = match &identity {
                Identity::Offline(name) => Auth::Offline(name),
                Identity::Online(acc) => {
                    account = acc.clone();
                    println!("playing as {}", account.name);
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
