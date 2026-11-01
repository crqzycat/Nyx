//! All accounts: any number of Microsoft accounts and offline accounts, and which one is in use.
//! Stored in `accounts.json`; the long-lived Microsoft refresh tokens go to the system credential store.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::auth::{self, Account, DeviceCode};
use crate::launch::offline_uuid;
use crate::paths::Dirs;
use crate::secret_store;

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct OfflineAccount {
    pub name: String,
    pub uuid: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Store {
    #[serde(default)]
    pub microsoft: Vec<Account>,
    #[serde(default)]
    pub offline: Vec<OfflineAccount>,
    /// `ms:<uuid>` or `offline:<uuid>`
    #[serde(default)]
    pub active: Option<String>,
}

/// What the UI shows for an account.
#[derive(Serialize, Debug, Clone)]
pub struct AccountView {
    pub id: String,
    /// `microsoft` or `offline`
    pub kind: String,
    pub name: String,
    pub uuid: String,
    pub active: bool,
    /// The login cannot be refreshed any more, the user has to sign in again
    pub needs_login: bool,
}

/// Who plays when a game starts.
pub enum Identity {
    Offline(String),
    Online(Account),
}

fn secret_key(uuid: &str) -> String {
    format!("ms-refresh-token-{uuid}")
}

impl Store {
    pub async fn load(dirs: &Dirs) -> Result<Store> {
        let mut store = match tokio::fs::read(dirs.accounts_file()).await {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let mut store = Store::default();
                // Nyx used to keep a single account in account.json
                if let Ok(Some(old)) = Account::load(&dirs.account_file()).await {
                    store.upsert_microsoft(old);
                    store.save(dirs).await?;
                    let _ = tokio::fs::remove_file(dirs.account_file()).await;
                }
                store
            }
            Err(e) => return Err(e.into()),
        };
        for account in &mut store.microsoft {
            if account.ms_refresh_token.is_empty() {
                if let Some(token) = secret_store::get(&secret_key(&account.uuid)) {
                    account.ms_refresh_token = token;
                }
            }
        }
        Ok(store)
    }

    pub async fn save(&self, dirs: &Dirs) -> Result<()> {
        let mut to_write = self.clone();
        for account in &mut to_write.microsoft {
            // keep the secret out of the file if the credential store takes it
            if !account.ms_refresh_token.is_empty()
                && secret_store::set(&secret_key(&account.uuid), &account.ms_refresh_token).is_ok()
            {
                account.ms_refresh_token = String::new();
            }
        }
        tokio::fs::create_dir_all(&dirs.root).await?;
        tokio::fs::write(dirs.accounts_file(), serde_json::to_vec_pretty(&to_write)?).await?;
        Ok(())
    }

    /// Adds or updates a Microsoft account and makes it the active one.
    pub fn upsert_microsoft(&mut self, account: Account) {
        self.active = Some(format!("ms:{}", account.uuid));
        match self.microsoft.iter().position(|a| a.uuid == account.uuid) {
            Some(i) => self.microsoft[i] = account,
            None => self.microsoft.push(account),
        }
    }

    /// Adds an offline account (3 to 16 letters, digits or underscores) and makes it the active one.
    pub fn add_offline(&mut self, name: &str) -> Result<()> {
        let name = name.trim();
        if !(3..=16).contains(&name.len()) || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            bail!("A player name has 3 to 16 letters, digits or underscores");
        }
        let uuid = offline_uuid(name);
        if !self.offline.iter().any(|a| a.uuid == uuid) {
            self.offline.push(OfflineAccount { name: name.to_string(), uuid: uuid.clone() });
        }
        self.active = Some(format!("offline:{uuid}"));
        Ok(())
    }

    pub fn set_active(&mut self, id: &str) -> Result<()> {
        let exists = match id.split_once(':') {
            Some(("ms", uuid)) => self.microsoft.iter().any(|a| a.uuid == uuid),
            Some(("offline", uuid)) => self.offline.iter().any(|a| a.uuid == uuid),
            _ => false,
        };
        if !exists {
            bail!("unknown account");
        }
        self.active = Some(id.to_string());
        Ok(())
    }

    pub fn remove(&mut self, id: &str) {
        match id.split_once(':') {
            Some(("ms", uuid)) => {
                self.microsoft.retain(|a| a.uuid != uuid);
                secret_store::delete(&secret_key(uuid));
            }
            Some(("offline", uuid)) => self.offline.retain(|a| a.uuid != uuid),
            _ => {}
        }
        if self.active.as_deref() == Some(id) {
            self.active = self
                .microsoft
                .first()
                .map(|a| format!("ms:{}", a.uuid))
                .or_else(|| self.offline.first().map(|a| format!("offline:{}", a.uuid)));
        }
    }

    pub fn views(&self) -> Vec<AccountView> {
        let mut out = Vec::new();
        for a in &self.microsoft {
            let id = format!("ms:{}", a.uuid);
            out.push(AccountView {
                active: self.active.as_deref() == Some(id.as_str()),
                id,
                kind: "microsoft".into(),
                name: a.name.clone(),
                uuid: a.uuid.clone(),
                needs_login: a.ms_refresh_token.is_empty() && !a.token_valid(),
            });
        }
        for a in &self.offline {
            let id = format!("offline:{}", a.uuid);
            out.push(AccountView {
                active: self.active.as_deref() == Some(id.as_str()),
                id,
                kind: "offline".into(),
                name: a.name.clone(),
                uuid: a.uuid.clone(),
                needs_login: false,
            });
        }
        out
    }
}

/// Signs in with a Microsoft account (device code flow) and makes it the active account.
pub async fn add_microsoft(
    client: &reqwest::Client,
    client_id: &str,
    dirs: &Dirs,
    on_code: impl FnOnce(&DeviceCode),
) -> Result<Account> {
    let account = auth::login_with_device_code(client, client_id, on_code).await?;
    let mut store = Store::load(dirs).await?;
    store.upsert_microsoft(account.clone());
    store.save(dirs).await?;
    Ok(account)
}

/// The identity for the next game start. Refreshes an expired Microsoft login on the way.
/// Without any account the game starts offline as "Player".
pub async fn resolve(client: &reqwest::Client, dirs: &Dirs, client_id: Option<&str>) -> Result<Identity> {
    let mut store = Store::load(dirs).await?;
    let Some(active) = store.active.clone() else {
        return Ok(Identity::Offline("Player".to_string()));
    };
    match active.split_once(':') {
        Some(("ms", uuid)) => {
            let i = store
                .microsoft
                .iter()
                .position(|a| a.uuid == uuid)
                .context("the selected account no longer exists")?;
            if store.microsoft[i].token_valid() {
                return Ok(Identity::Online(store.microsoft[i].clone()));
            }
            if store.microsoft[i].ms_refresh_token.is_empty() {
                bail!("Please sign in to this account again (Settings > Account)");
            }
            let client_id = client_id.context("no Microsoft client ID to refresh the login")?;
            let fresh = auth::refresh_account(client, client_id, &store.microsoft[i])
                .await
                .context("could not refresh the Microsoft login, sign in again in Settings > Account")?;
            store.microsoft[i] = fresh.clone();
            store.save(dirs).await?;
            Ok(Identity::Online(fresh))
        }
        Some(("offline", uuid)) => {
            let account = store
                .offline
                .iter()
                .find(|a| a.uuid == uuid)
                .context("the selected account no longer exists")?;
            Ok(Identity::Offline(account.name.clone()))
        }
        _ => bail!("unknown account"),
    }
}
