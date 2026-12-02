//! Mod profiles inside one instance: named sets of enabled mods ("PvP", "Building") that are switched with one
//! click. A profile only remembers which mods are on. All mods stay in the folder, switching only turns them
//! on and off, so nothing is lost and no download is needed.
//!
//! Mods are matched by file name first and then by their name without the version, so a profile keeps working
//! after a mod was updated (`sodium-0.5.jar` -> `sodium-0.6.jar`).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use crate::packdiff::loose_key;

/// A mod file of the instance, as the mod list shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub filename: String,
    pub enabled: bool,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq, Eq)]
pub struct Profiles {
    /// The profile that was switched to last (it may have been changed since, see `is_dirty`)
    #[serde(default)]
    pub active: Option<String>,
    /// Name -> the file names of the mods that are on (without `.disabled`)
    #[serde(default)]
    pub profiles: BTreeMap<String, Vec<String>>,
}

/// The file name of a mod whether it is on or off.
pub fn base_name(filename: &str) -> &str {
    filename.strip_suffix(".disabled").unwrap_or(filename)
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Files that are off but belong to the profile
    pub enable: Vec<String>,
    /// Files that are on but do not belong to the profile
    pub disable: Vec<String>,
    /// Mods of the profile that are not in the folder any more
    pub missing: Vec<String>,
}

/// What switching to `profile` changes. Pure: nothing is touched.
pub fn plan(entries: &[Entry], profile: &[String]) -> Plan {
    let names: HashSet<&str> = profile.iter().map(|p| base_name(p)).collect();
    let keys: HashSet<String> = profile.iter().map(|p| loose_key(base_name(p))).collect();
    let belongs = |file: &str| names.contains(base_name(file)) || keys.contains(&loose_key(base_name(file)));
    let mut plan = Plan::default();
    for e in entries {
        match (belongs(&e.filename), e.enabled) {
            (true, false) => plan.enable.push(e.filename.clone()),
            (false, true) => plan.disable.push(e.filename.clone()),
            _ => {}
        }
    }
    let have_names: HashSet<&str> = entries.iter().map(|e| base_name(&e.filename)).collect();
    let have_keys: HashSet<String> = entries.iter().map(|e| loose_key(base_name(&e.filename))).collect();
    plan.missing = profile
        .iter()
        .map(|p| base_name(p).to_string())
        .filter(|p| !have_names.contains(p.as_str()) && !have_keys.contains(&loose_key(p)))
        .collect();
    plan
}

/// The mods that are on right now (sorted file names), what a new profile remembers.
pub fn current(entries: &[Entry]) -> Vec<String> {
    let mut v: Vec<String> = entries.iter().filter(|e| e.enabled).map(|e| base_name(&e.filename).to_string()).collect();
    v.sort();
    v.dedup();
    v
}

/// The mods on and off differ from the profile (a mod was switched by hand after switching to the profile).
pub fn is_dirty(entries: &[Entry], profile: &[String]) -> bool {
    let p = plan(entries, profile);
    !p.enable.is_empty() || !p.disable.is_empty()
}

/// A profile name for the file: trimmed, 1 to 40 characters, no control characters.
pub fn clean_name(name: &str) -> Result<String, String> {
    let n = name.trim();
    if n.is_empty() || n.chars().count() > 40 || n.chars().any(char::is_control) {
        return Err("Give the profile a name of up to 40 characters".into());
    }
    Ok(n.to_string())
}

impl Profiles {
    /// Missing or unreadable file: no profiles.
    pub fn load(path: &Path) -> Profiles {
        std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    /// Written under another name first and renamed, so a cut-off write never leaves half a file.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let tmp = path.with_extension("json.tmp");
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, path).map_err(|e| e.to_string())
    }

    /// The list for the window: names with the number of mods, the active one and whether it was changed.
    pub fn view(&self, entries: &[Entry]) -> serde_json::Value {
        let dirty = self.active.as_ref().and_then(|a| self.profiles.get(a)).is_some_and(|p| is_dirty(entries, p));
        serde_json::json!({
            "active": self.active,
            "dirty": dirty,
            "profiles": self.profiles.iter().map(|(n, m)| serde_json::json!({ "name": n, "count": m.len() })).collect::<Vec<_>>(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(name: &str, on: bool) -> Entry {
        Entry { filename: name.to_string(), enabled: on }
    }

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn folder() -> Vec<Entry> {
        vec![
            e("sodium-fabric-0.5.8.jar", true),
            e("lithium-fabric-0.12.jar", true),
            e("fabric-api-0.97.jar", true),
            e("bedrock-miner-1.2.jar.disabled", false),
            e("replaymod-1.20.jar.disabled", false),
        ]
    }

    #[test]
    fn switching_turns_the_right_mods_on_and_off() {
        // "PvP": the performance mods and the API, nothing for building
        let pvp = names(&["sodium-fabric-0.5.8.jar", "fabric-api-0.97.jar"]);
        let p = plan(&folder(), &pvp);
        assert_eq!(p.disable, ["lithium-fabric-0.12.jar"]);
        assert!(p.enable.is_empty() && p.missing.is_empty());
        // "Building": adds the two that are off
        let build = names(&["sodium-fabric-0.5.8.jar", "fabric-api-0.97.jar", "bedrock-miner-1.2.jar", "replaymod-1.20.jar"]);
        let p = plan(&folder(), &build);
        assert_eq!(p.enable, ["bedrock-miner-1.2.jar.disabled", "replaymod-1.20.jar.disabled"]);
        assert_eq!(p.disable, ["lithium-fabric-0.12.jar"]);
    }

    #[test]
    fn a_profile_survives_a_mod_update() {
        let profile = names(&["sodium-fabric-0.5.8.jar", "fabric-api-0.97.jar"]);
        let updated = vec![e("sodium-fabric-0.6.0.jar", false), e("fabric-api-0.98.jar", true), e("lithium-fabric-0.13.jar", true)];
        let p = plan(&updated, &profile);
        assert_eq!(p.enable, ["sodium-fabric-0.6.0.jar"]);
        assert_eq!(p.disable, ["lithium-fabric-0.13.jar"]);
        assert!(p.missing.is_empty());
    }

    #[test]
    fn a_removed_mod_is_reported_not_forgotten() {
        let p = plan(&folder(), &names(&["sodium-fabric-0.5.8.jar", "gone-mod-2.0.jar"]));
        assert_eq!(p.missing, ["gone-mod-2.0.jar"]);
    }

    #[test]
    fn similar_names_are_different_mods() {
        let entries = vec![e("sodium-0.5.jar", true), e("sodium-extra-0.5.jar", false)];
        let p = plan(&entries, &names(&["sodium-0.5.jar"]));
        assert!(p.enable.is_empty(), "sodium-extra is another mod");
        assert_eq!(p.disable, Vec::<String>::new());
    }

    #[test]
    fn current_and_dirty() {
        let now = current(&folder());
        assert_eq!(now, ["fabric-api-0.97.jar", "lithium-fabric-0.12.jar", "sodium-fabric-0.5.8.jar"]);
        assert!(!is_dirty(&folder(), &now));
        // a mod is turned off by hand afterwards
        let mut changed = folder();
        changed[1].enabled = false;
        assert!(is_dirty(&changed, &now));
    }

    #[test]
    fn names_are_cleaned() {
        assert_eq!(clean_name("  PvP  ").unwrap(), "PvP");
        assert!(clean_name("   ").is_err());
        assert!(clean_name(&"x".repeat(41)).is_err());
        assert!(clean_name("a\nb").is_err());
    }

    #[test]
    fn file_round_trip_and_bad_files() {
        let dir = std::env::temp_dir().join(format!("nyx-modprofiles-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("p.json");
        assert_eq!(Profiles::load(&path), Profiles::default());
        let mut p = Profiles::default();
        p.profiles.insert("PvP".into(), names(&["a.jar"]));
        p.active = Some("PvP".into());
        p.save(&path).unwrap();
        assert_eq!(Profiles::load(&path), p);
        assert!(!dir.join("p.json.tmp").exists());
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(Profiles::load(&path), Profiles::default());
        let v = p.view(&[e("a.jar", true)]);
        assert_eq!((v["active"].as_str(), v["dirty"].as_bool(), v["profiles"][0]["count"].as_u64()), (Some("PvP"), Some(false), Some(1)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
