//! Build-time configuration.

/// Application (client) ID of the Azure app that Nyx uses for the Microsoft login.
///
/// It is a public identifier, not a secret: every launcher ships with its own. Paste the ID of your
/// approved Azure app between the quotes before you build a release, so players never have to enter
/// anything. (The environment variable `NYX_CLIENT_ID` at build time takes precedence.)
pub const CLIENT_ID: &str = "6bca8bcc-4ce6-4bed-95a2-37ab7dbe7cbb";

pub fn built_in_client_id() -> Option<&'static str> {
    option_env!("NYX_CLIENT_ID")
        .filter(|s| !s.trim().is_empty())
        .or(Some(CLIENT_ID).filter(|s| !s.trim().is_empty()))
}
