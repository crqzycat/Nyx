//! Secrets in the system credential store instead of a plain file.
//!
//! On Windows this is the Credential Manager. Values are split into small pieces because a single
//! entry is limited in size and Microsoft refresh tokens are long. On other systems nothing is stored
//! here (`set` fails), and the caller keeps the secret in its file as before.

#[cfg(windows)]
mod imp {
    const SERVICE: &str = "Nyx";
    const CHUNK: usize = 500;

    fn entry(name: &str) -> keyring::Result<keyring::Entry> {
        keyring::Entry::new(SERVICE, name)
    }

    pub fn set(name: &str, value: &str) -> Result<(), String> {
        let chars: Vec<char> = value.chars().collect();
        let chunks: Vec<String> = chars.chunks(CHUNK).map(|c| c.iter().collect()).collect();
        for (i, chunk) in chunks.iter().enumerate() {
            entry(&format!("{name}-{i}"))
                .and_then(|e| e.set_password(chunk))
                .map_err(|e| e.to_string())?;
        }
        entry(&format!("{name}-count"))
            .and_then(|e| e.set_password(&chunks.len().to_string()))
            .map_err(|e| e.to_string())
    }

    pub fn get(name: &str) -> Option<String> {
        let count: usize = entry(&format!("{name}-count")).ok()?.get_password().ok()?.parse().ok()?;
        let mut out = String::new();
        for i in 0..count {
            out.push_str(&entry(&format!("{name}-{i}")).ok()?.get_password().ok()?);
        }
        Some(out)
    }

    pub fn delete(name: &str) {
        if let Some(count) = entry(&format!("{name}-count"))
            .ok()
            .and_then(|e| e.get_password().ok())
            .and_then(|c| c.parse::<usize>().ok())
        {
            for i in 0..count {
                if let Ok(e) = entry(&format!("{name}-{i}")) {
                    let _ = e.delete_credential();
                }
            }
        }
        if let Ok(e) = entry(&format!("{name}-count")) {
            let _ = e.delete_credential();
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn set(_name: &str, _value: &str) -> Result<(), String> {
        Err("no credential store on this system".to_string())
    }

    pub fn get(_name: &str) -> Option<String> {
        None
    }

    pub fn delete(_name: &str) {}
}

pub use imp::{delete, get, set};
