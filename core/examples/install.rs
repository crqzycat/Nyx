use anyhow::Context;
use nyx_core::{
    http_client,
    install::install_version,
    manifest::fetch_manifest,
    paths::Dirs,
    rules::Os,
    version::load_version,
};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let client = http_client()?;
    let manifest = fetch_manifest(&client).await?;
    let id = std::env::args().nth(1).unwrap_or_else(|| manifest.latest.release.clone());
    let entry = manifest.find(&id).with_context(|| format!("unknown version {id}"))?;

    let dirs = Dirs::default_root()?;
    println!("installing {id} into {}", dirs.root.display());

    let v = load_version(&client, &dirs, entry).await?;
    println!(
        "main class: {}, java: {:?}",
        v.main_class,
        v.java_version.as_ref().map(|j| j.major_version)
    );

    let installed = install_version(&client, &dirs, &v, &Os::current(), |done, total| {
        if done % 100 == 0 || done == total {
            println!("{done}/{total}");
        }
    })
    .await?;

    println!(
        "done: {} classpath libs, {} native jars, client jar at {}",
        installed.classpath.len(),
        installed.native_jars.len(),
        installed.client_jar.display()
    );
    Ok(())
}
