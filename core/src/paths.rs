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

impl Dirs {
    pub fn libraries_root(&self) -> PathBuf {
        self.root.join("libraries")
    }

    pub fn assets_root(&self) -> PathBuf {
        self.root.join("assets")
    }

    pub fn natives(&self, version_id: &str) -> PathBuf {
        self.root.join("versions").join(version_id).join("natives")
    }

    /// Folder for Java runtimes downloaded by Nyx.
    pub fn runtime_dir(&self) -> PathBuf {
        self.root.join("runtime")
    }

    pub fn runtime(&self, major: u32) -> PathBuf {
        self.runtime_dir().join(major.to_string())
    }
}

impl Dirs {
    pub fn settings_file(&self) -> PathBuf {
        self.root.join("settings.json")
    }

    pub fn accounts_file(&self) -> PathBuf {
        self.root.join("accounts.json")
    }

    /// The single account file of older Nyx versions (read once to migrate)
    pub fn account_file(&self) -> PathBuf {
        self.root.join("account.json")
    }
}

impl Dirs {
    pub fn instances_dir(&self) -> PathBuf {
        self.root.join("instances")
    }

    pub fn instance_dir(&self, id: &str) -> PathBuf {
        self.instances_dir().join(id)
    }
}
