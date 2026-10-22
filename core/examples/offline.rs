use anyhow::Context;
use nyx_core::{
    fabric,
    http_client,
    install::install_version,
    java::ensure_java,
    launch::{prepare_launch, spawn_game, LaunchOptions},
    manifest::fetch_manifest,
    paths::Dirs,
    rules::Os,
    version::load_version,
};

/// Usage: cargo run -p nyx-core --example offline -- [version] [player name] [fabric]
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let client = http_client()?;
    let manifest = fetch_manifest(&client).await?;
    let id = args.next().unwrap_or_else(|| manifest.latest.release.clone());
    let name = args.next().unwrap_or_else(|| "Player".to_string());
    let use_fabric = args.next().as_deref() == Some("fabric");
    let entry = manifest.find(&id).with_context(|| format!("unknown version {id}"))?;

    let os = Os::current();
    let dirs = Dirs::default_root()?;
    let vanilla = load_version(&client, &dirs, entry).await?;

    let v = if use_fabric {
        let loader = fabric::latest_loader(&client, &id).await?;
        println!("using Fabric loader {loader}");
        fabric::load_fabric_version(&client, &dirs, &vanilla, &loader).await?
    } else {
        vanilla
    };

    let installed = install_version(&client, &dirs, &v, &os, |done, total| {
        if done % 200 == 0 || done == total {
            println!("downloaded {done}/{total}");
        }
    })
    .await?;

    let major = v.java_version.as_ref().map(|j| j.major_version).unwrap_or(8);
    println!("looking for Java {major} (downloads one if missing)");
    let java = ensure_java(&client, &dirs, major, &os).await?;
    println!("using {}", java.display());

    let instance = if use_fabric { format!("{id}-fabric") } else { id.clone() };
    let game_dir = dirs.root.join("instances").join(instance);
    let opts = LaunchOptions::offline(java, game_dir, &name);
    let cmd = prepare_launch(&v, &installed, &dirs, &opts, &os).await?;

    println!("starting Minecraft {id} as {name}");
    let status = spawn_game(&cmd)?.wait().await?;
    println!("game exited: {status}");
    Ok(())
}
