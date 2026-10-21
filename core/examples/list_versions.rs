use nyx_core::manifest::fetch_manifest;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let client = reqwest::Client::new();
    let m = fetch_manifest(&client).await?;
    println!("latest release: {}", m.latest.release);
    for v in m.versions.iter().filter(|v| v.kind == "release").take(5) {
        println!("{} -> {}", v.id, v.url);
    }
    Ok(())
}
