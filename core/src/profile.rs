//! A mod loader profile (the JSON a loader adds on top of a vanilla version) and how it is merged.

use std::collections::HashSet;

use serde::Deserialize;

use crate::version::{Library, VersionJson};

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct LoaderProfile {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub main_class: String,
    pub arguments: Option<crate::version::Arguments>,
    /// Old format (Forge for Minecraft before 1.13)
    pub minecraft_arguments: Option<String>,
    #[serde(default)]
    pub libraries: Vec<Library>,
}

/// `group:artifact[:classifier]` without the version, so a newer library of the loader replaces the vanilla one.
fn lib_key(name: &str) -> String {
    let mut parts = name.split('@').next().unwrap_or(name).split(':');
    let group = parts.next().unwrap_or("");
    let artifact = parts.next().unwrap_or("");
    let _version = parts.next();
    let classifier = parts.next().unwrap_or("");
    format!("{group}:{artifact}:{classifier}")
}

/// Puts the loader on top of the vanilla version: loader libraries first, arguments appended.
pub fn merge(mut v: VersionJson, p: LoaderProfile) -> VersionJson {
    v.inherits_from = Some(v.id.clone());
    v.id = p.id;
    if let Some(kind) = p.kind {
        v.kind = kind;
    }
    v.main_class = p.main_class;

    let replaced: HashSet<String> = p.libraries.iter().map(|l| lib_key(&l.name)).collect();
    let mut libs = p.libraries;
    libs.extend(
        std::mem::take(&mut v.libraries)
            .into_iter()
            .filter(|l| !replaced.contains(&lib_key(&l.name))),
    );
    v.libraries = libs;

    if let Some(extra) = p.arguments {
        let mut args = v.arguments.take().unwrap_or_default();
        args.game.extend(extra.game);
        args.jvm.extend(extra.jvm);
        v.arguments = Some(args);
    }
    if let Some(legacy) = p.minecraft_arguments {
        v.minecraft_arguments = Some(legacy);
    }
    v
}
