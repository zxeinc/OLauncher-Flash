//! Вычисление правил `rules` из метаданных Mojang.

use super::model::{Argument, OsRule, Rule};
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct Env {
    pub os: String,
    pub arch: String,
    pub features: HashMap<String, bool>,
}

impl Default for Env {
    fn default() -> Self {
        Self::current()
    }
}

impl Env {
    pub fn current() -> Self {
        let os = if cfg!(windows) {
            "windows"
        } else if cfg!(target_os = "macos") {
            "osx"
        } else {
            "linux"
        };
        let arch = if cfg!(target_arch = "x86_64") {
            "x86_64"
        } else if cfg!(target_arch = "x86") {
            "x86"
        } else if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "unknown"
        };
        Self {
            os: os.to_string(),
            arch: arch.to_string(),
            features: HashMap::new(),
        }
    }

    pub fn feature(&self, name: &str) -> bool {
        self.features.get(name).copied().unwrap_or(false)
    }

    /// Ключ платформы в `all.json` рантаймов Java Mojang.
    pub fn runtime_platform(&self) -> &'static str {
        if self.os == "windows" {
            match self.arch.as_str() {
                "x86" => "windows-x86",
                "arm64" => "windows-arm64",
                _ => "windows-x64",
            }
        } else if self.os == "osx" {
            if self.arch == "arm64" {
                "mac-os-arm64"
            } else {
                "mac-os"
            }
        } else if self.arch == "x86" {
            "linux-i386"
        } else {
            "linux"
        }
    }
}

/// Нет правил — разрешено; иначе последнее совпавшее правило задаёт результат.
pub fn allowed(rules: Option<&Vec<Rule>>, env: &Env) -> bool {
    let Some(rules) = rules else {
        return true;
    };
    if rules.is_empty() {
        return true;
    }
    let mut allow = false;
    for rule in rules {
        if matches_rule(rule, env) {
            allow = rule.action == "allow";
        }
    }
    allow
}

fn matches_rule(rule: &Rule, env: &Env) -> bool {
    if let Some(os) = &rule.os {
        if !matches_os(os, env) {
            return false;
        }
    }
    if let Some(features) = &rule.features {
        for (name, value) in features {
            if env.feature(name) != *value {
                return false;
            }
        }
    }
    true
}

fn matches_os(os: &OsRule, env: &Env) -> bool {
    if let Some(name) = &os.name {
        if name != &env.os {
            return false;
        }
    }
    if let Some(arch) = &os.arch {
        if arch != &env.arch {
            return false;
        }
    }
    // `version` — регулярное выражение, в актуальных версиях Minecraft для
    // Windows не используется. Если появится, сюда добавится проверка.
    true
}

/// Значения аргумента с учётом его правил.
pub fn argument_values(argument: &Argument, env: &Env) -> Vec<String> {
    match argument {
        Argument::Plain(value) => vec![value.clone()],
        Argument::Conditional { rules, value } => {
            if allowed(Some(rules), env) {
                value.to_vec()
            } else {
                Vec::new()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta::model::OsRule;

    #[test]
    fn no_rules_allows() {
        assert!(allowed(None, &Env::current()));
    }

    #[test]
    fn last_match_wins() {
        let rules = vec![
            Rule {
                action: "allow".into(),
                ..Default::default()
            },
            Rule {
                action: "disallow".into(),
                os: Some(OsRule {
                    name: Some("windows".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
        ];
        assert!(!allowed(Some(&rules), &Env::current()));
    }

    #[test]
    fn features_filter() {
        let mut env = Env::current();
        let rules = vec![Rule {
            action: "allow".into(),
            features: Some(HashMap::from([("has_custom_resolution".to_string(), true)])),
            ..Default::default()
        }];
        assert!(!allowed(Some(&rules), &env));
        env.features.insert("has_custom_resolution".into(), true);
        assert!(allowed(Some(&rules), &env));
    }
}
