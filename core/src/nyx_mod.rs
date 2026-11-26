//! Nyx-Mod: the companion mod that ships inside the launcher and goes into Fabric instances.
//! It is not on Modrinth, so the launcher copies the bundled jar itself.

use std::io::Read;

use anyhow::Result;
use serde::Serialize;

use crate::{
    instance::{Instance, Loader},
    mods::{self, Kind},
    paths::Dirs,
};

/// The mod as built for this launcher version.
const JAR: &[u8] = include_bytes!("../resources/nyx-mod.jar");
/// Id used in `mods.json` (not a Modrinth project).
pub const PROJECT_ID: &str = "nyx-mod";
/// The Minecraft version the bundled mod is built for. Other versions are skipped.
pub const MC_VERSION: &str = "26.3";
/// Nyx-Mod needs Fabric API. Modrinth project id of Fabric API.
const FABRIC_API: &str = "P7dR8mSH";
/// Name of the jar inside the instance's `mods` folder. A new launcher version replaces it.
const FILE_NAME: &str = "nyx-mod.jar";

/// The version of the bundled mod, read from its `fabric.mod.json`.
pub fn bundled_version() -> String {
    let parsed = (|| -> Option<String> {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(JAR)).ok()?;
        let mut file = zip.by_name("fabric.mod.json").ok()?;
        let mut text = String::new();
        file.read_to_string(&mut text).ok()?;
        let json: serde_json::Value = serde_json::from_str(&text).ok()?;
        json["version"].as_str().map(str::to_string)
    })();
    parsed.unwrap_or_else(|| "unknown".to_string())
}

/// True if the bundled mod can run in this instance.
pub fn supports(inst: &Instance) -> bool {
    inst.loader == Loader::Fabric && inst.mc_version == MC_VERSION
}

/// Puts Nyx-Mod and Fabric API into one instance. Returns false if the instance is not supported.
/// An older Nyx-Mod in the instance is replaced.
pub async fn install_into(client: &reqwest::Client, dirs: &Dirs, inst: &Instance) -> Result<bool> {
    if !supports(inst) {
        return Ok(false);
    }
    let version = bundled_version();
    mods::add_bundled(dirs, inst, PROJECT_ID, "Nyx-Mod", &version, FILE_NAME, JAR).await?;
    // Mods that are already there are skipped by install()
    mods::install(client, dirs, inst, Kind::Mod, None, FABRIC_API).await?;
    Ok(true)
}

#[derive(Serialize, Default, Debug, Clone)]
pub struct AddAllReport {
    pub added: Vec<String>,
    /// Instances that are not Fabric with Minecraft 26.3
    pub skipped: Vec<String>,
    /// Instance name and error text
    pub failed: Vec<(String, String)>,
}

/// Puts Nyx-Mod into every instance that supports it.
pub async fn add_to_all(client: &reqwest::Client, dirs: &Dirs) -> Result<AddAllReport> {
    let mut report = AddAllReport::default();
    for inst in Instance::list(dirs).await? {
        match install_into(client, dirs, &inst).await {
            Ok(true) => report.added.push(inst.name.clone()),
            Ok(false) => report.skipped.push(inst.name.clone()),
            Err(e) => report.failed.push((inst.name.clone(), format!("{e:#}"))),
        }
    }
    Ok(report)
}
