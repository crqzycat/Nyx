//! One place that knows how to ask each loader which versions it has.

use std::collections::HashSet;

use anyhow::Result;

use crate::fabric;
use crate::forge::{self, Flavor};
use crate::instance::Loader;

/// Minecraft versions the loader supports. `None` for Vanilla (everything).
pub async fn supported_game_versions(client: &reqwest::Client, loader: Loader) -> Result<Option<HashSet<String>>> {
    Ok(match loader {
        Loader::Vanilla => None,
        Loader::Fabric => Some(fabric::supported_game_versions(client, &fabric::FABRIC).await?),
        Loader::Quilt => Some(fabric::supported_game_versions(client, &fabric::QUILT).await?),
        Loader::Forge => Some(forge::game_versions(client, Flavor::Forge).await?),
        Loader::NeoForge => Some(forge::game_versions(client, Flavor::NeoForge).await?),
    })
}

/// Loader versions for a Minecraft version, the best choice first.
pub async fn loader_versions(client: &reqwest::Client, loader: Loader, mc: &str) -> Result<Vec<String>> {
    match loader {
        Loader::Vanilla => Ok(Vec::new()),
        Loader::Fabric => fabric::loader_versions(client, &fabric::FABRIC, mc).await,
        Loader::Quilt => fabric::loader_versions(client, &fabric::QUILT, mc).await,
        Loader::Forge => forge::versions_for(client, Flavor::Forge, mc).await,
        Loader::NeoForge => forge::versions_for(client, Flavor::NeoForge, mc).await,
    }
}

/// The version Nyx picks when you do not choose one.
pub async fn latest_loader(client: &reqwest::Client, loader: Loader, mc: &str) -> Result<String> {
    match loader {
        Loader::Vanilla => anyhow::bail!("Vanilla has no loader"),
        Loader::Fabric => fabric::latest_loader(client, &fabric::FABRIC, mc).await,
        Loader::Quilt => fabric::latest_loader(client, &fabric::QUILT, mc).await,
        Loader::Forge => forge::latest(client, Flavor::Forge, mc).await,
        Loader::NeoForge => forge::latest(client, Flavor::NeoForge, mc).await,
    }
}
