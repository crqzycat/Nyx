//! Nyx core: launcher logic without any UI dependency.

pub mod accounts;
pub mod auth;
pub mod config;
pub mod download;
pub mod fabric;
pub mod forge;
pub mod files;
pub mod install;
pub mod instance;
pub mod java;
pub mod launch;
pub mod launchers;
pub mod loaders;
pub mod manifest;
pub mod modrinth;
pub mod modpack;
pub mod mods;
pub mod nyx_capes;
pub mod nyx_mod;
pub mod paths;
pub mod profile;
pub mod rules;
pub mod secret_store;
pub mod settings;
pub mod skins;
pub mod version;

/// Shared HTTP client with a Nyx user agent.
pub fn http_client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(8))
        .user_agent(concat!("crqzycat/Nyx/", env!("CARGO_PKG_VERSION")))
        .build()
}
