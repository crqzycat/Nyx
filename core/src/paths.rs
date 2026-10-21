use std::path::PathBuf;

use anyhow::{Context, Result};

/// Directory layout, compatible with the vanilla launcher structure.
#[derive(Debug, Clone)]
pub struct Dirs {
    pub root: PathBuf,
}

impl Dirs {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// `%APPDATA%\Nyx` on Windows, `~/.local/share/Nyx` on Linux, etc.
    pub fn default_root() -> Result<Self> {
        let base = directories::BaseDirs::new().context("could not determine home directory")?;
        Ok(Self::new(base.data_dir().join("Nyx")))
    }

    pub fn library(&self, rel: &str) -> PathBuf {
        self.root.join("libraries").join(rel)
    }

    pub fn asset_index_file(&self, id: &str) -> PathBuf {
        self.root.join("assets").join("indexes").join(format!("{id}.json"))
    }

    pub fn asset_object(&self, hash: &str) -> PathBuf {
        self.root.join("assets").join("objects").join(&hash[..2]).join(hash)
    }

    pub fn version_json(&self, id: &str) -> PathBuf {
        self.root.join("versions").join(id).join(format!("{id}.json"))
    }

    pub fn client_jar(&self, id: &str) -> PathBuf {
        self.root.join("versions").join(id).join(format!("{id}.jar"))
    }
}
