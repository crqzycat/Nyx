use std::collections::HashMap;

use serde::Deserialize;

#[derive(Deserialize, Debug, Clone)]
pub struct Rule {
    pub action: RuleAction,
    pub os: Option<OsRule>,
    pub features: Option<HashMap<String, bool>>,
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RuleAction {
    Allow,
    Disallow,
}

#[derive(Deserialize, Debug, Clone)]
pub struct OsRule {
    pub name: Option<String>,
    pub arch: Option<String>,
    /// Regex on the OS version. Not evaluated yet.
    pub version: Option<String>,
}

/// The OS in Mojang's naming: `windows`, `linux`, `osx`.
#[derive(Debug, Clone)]
pub struct Os {
    pub name: &'static str,
    pub arch: &'static str,
}

impl Os {
    pub fn current() -> Self {
        let name = if cfg!(target_os = "windows") {
            "windows"
        } else if cfg!(target_os = "macos") {
            "osx"
        } else {
            "linux"
        };
        let arch = match std::env::consts::ARCH {
            "aarch64" => "arm64",
            other => other,
        };
        Self { name, arch }
    }
}

fn rule_matches(rule: &Rule, os: &Os, features: &HashMap<String, bool>) -> bool {
    if let Some(r) = &rule.os {
        if r.name.as_deref().is_some_and(|n| n != os.name) {
            return false;
        }
        if r.arch.as_deref().is_some_and(|a| a != os.arch) {
            return false;
        }
    }
    if let Some(required) = &rule.features {
        for (key, want) in required {
            if features.get(key).copied().unwrap_or(false) != *want {
                return false;
            }
        }
    }
    true
}

/// No rules means allowed. Otherwise the last matching rule wins, default is disallow.
pub fn rules_allow(rules: &[Rule], os: &Os, features: &HashMap<String, bool>) -> bool {
    if rules.is_empty() {
        return true;
    }
    let mut allowed = false;
    for rule in rules {
        if rule_matches(rule, os, features) {
            allowed = rule.action == RuleAction::Allow;
        }
    }
    allowed
}
