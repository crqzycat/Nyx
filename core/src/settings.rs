//! Global launcher settings (`settings.json` in the Nyx folder).

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::paths::Dirs;

fn default_min() -> u32 {
    512
}

fn default_max() -> u32 {
    2048
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Settings {
    /// Memory for newly created instances
    #[serde(default = "default_min")]
    pub default_min_mem_mb: u32,
    #[serde(default = "default_max")]
    pub default_max_mem_mb: u32,
    /// Use this Java instead of finding or downloading one
    #[serde(default)]
    pub java_path: Option<String>,
    /// Application (client) ID of the Azure app used for the Microsoft login
    #[serde(default)]
    pub client_id: Option<String>,
    /// Put Nyx-Mod into every new Fabric instance
    #[serde(default = "default_true")]
    pub nyx_mod_auto_add: bool,
    /// The Nyx-Mod version the user was already asked about
    #[serde(default)]
    pub nyx_mod_seen: String,
}

fn default_true() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_min_mem_mb: default_min(),
            default_max_mem_mb: default_max(),
            java_path: None,
            client_id: None,
            nyx_mod_auto_add: true,
            nyx_mod_seen: String::new(),
        }
    }
}

impl Settings {
    pub async fn load(dirs: &Dirs) -> Settings {
        match tokio::fs::read(dirs.settings_file()).await {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
            Err(_) => Settings::default(),
        }
    }

    pub async fn save(&self, dirs: &Dirs) -> Result<()> {
        tokio::fs::create_dir_all(&dirs.root).await?;
        tokio::fs::write(dirs.settings_file(), serde_json::to_vec_pretty(self)?).await?;
        Ok(())
    }
}
