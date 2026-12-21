use crate::snapshot::{Fact, Group, Policy, State};
use crate::{
    discovery::{TEMPLATES, VALUES, read},
    model::{Scope, Status::*},
};
use std::{collections::BTreeMap, path::Path};

pub fn key_valid(k: &str) -> bool {
    k.len() <= 128
        && k.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && k.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

#[derive(Default)]
struct Parsed {
    empty: BTreeMap<String, bool>,
    malformed: bool,
    duplicate: bool,
}

// Consume a complete quoted value before treating another line as a key.
// Only a boolean survives parsing, even for templates.
fn parse(input: &str) -> Parsed {
    let mut out = Parsed::default();
    let mut lines = input.trim_start_matches('\u{feff}').lines();
    while let Some(line) = lines.next() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line
            .strip_prefix("export")
            .filter(|rest| rest.starts_with(char::is_whitespace))
            .unwrap_or(line);
        let Some((key, value)) = line.split_once('=') else {
            out.malformed = true;
            continue;
        };
        let key = key.trim();
        let value = value.trim_start();
        let empty = if let Some(q @ ('\'' | '"')) = value.chars().next() {
            let mut segment = &value[1..];
            let mut multiline = false;
            'quoted: loop {
                let mut escaped = false;
                for (i, c) in segment.char_indices() {
                    if c == q && !escaped {
                        let tail = segment[i + 1..].trim_start();
                        if !tail.is_empty() && !tail.starts_with('#') {
                            out.malformed = true
                        }
                        break 'quoted !multiline && i == 0;
                    }
                    escaped = c == '\\' && !escaped;
                }
                let Some(next) = lines.next() else {
                    out.malformed = true;
                    return out;
                };
                multiline = true;
                segment = next;
            }
        } else {
            value.is_empty() || value.starts_with('#')
        };
        if !key_valid(key) {
            out.malformed = true;
            continue;
        }
        if out.empty.len() >= 512 {
            out.malformed = true;
            break;
        }
        if out.empty.insert(key.to_owned(), empty).is_some() {
            out.duplicate = true
        }
    }
    out
}

#[derive(Default)]
pub struct ComposeEnv {
    empty: BTreeMap<String, bool>,
    pub uncertain: bool,
}
impl ComposeEnv {
    pub fn state(&self, key: &str) -> Option<bool> {
        std::env::var_os(key)
            .map(|v| v.is_empty())
            .or_else(|| self.empty.get(key).copied())
    }
}
pub fn compose_env(dir: &Path, s: &mut Scope) -> ComposeEnv {
    if let Some(raw) = read(dir, ".env", s) {
        let parsed = parse(&raw);
        ComposeEnv {
            empty: parsed.empty,
            uncertain: parsed.malformed,
        }
    } else {
        ComposeEnv {
            uncertain: crate::discovery::exists(&dir.join(".env")),
            ..Default::default()
        }
    }
}

fn templates_source(source: &str, config: &crate::config::Environment) -> bool {
    TEMPLATES.contains(&source) || config.template.as_deref() == Some(source)
}

pub fn check(dir: &Path, s: &mut Scope, config: &crate::config::Environment) -> Option<ComposeEnv> {
    let mut compose = None;
    let templates = config
        .template
        .as_deref()
        .map(|t| vec![t])
        .unwrap_or_else(|| TEMPLATES.to_vec());
    let values = config
        .files
        .as_ref()
        .map(|files| files.iter().map(String::as_str).collect::<Vec<_>>())
        .unwrap_or_else(|| VALUES.to_vec());
    let mut wanted = BTreeMap::new();
    let mut defaults = std::collections::BTreeSet::new();
    let mut available = BTreeMap::new();
    let mut uncertain = false;
    let mut has_file = false;
    for (template, files) in [(true, templates), (false, values)] {
        for file in files {
            let Some(data) = read(dir, file, s) else {
                uncertain |= !template && crate::discovery::exists(&dir.join(file));
                if !template && config.files.is_some() && !crate::discovery::exists(&dir.join(file))
                {
                    s.push(
                        "ED020",
                        "environment",
                        file,
                        Warn,
                        "Configured value file missing.",
                        "config",
                    );
                }
                if template && config.template.is_some() {
                    s.push(
                        "ED020",
                        "environment",
                        file,
                        Warn,
                        "Configured template unavailable.",
                        "config",
                    );
                }
                continue;
            };
            let parsed = parse(&data);
            if !template && file == ".env" {
                compose = Some(ComposeEnv {
                    empty: parsed.empty.clone(),
                    uncertain: parsed.malformed,
                });
            }
            if parsed.malformed {
                s.push(
                    "ED025",
                    "environment",
                    file,
                    Warn,
                    "Malformed or unsupported assignment.",
                    file,
                );
                uncertain |= !template;
            }
            if parsed.duplicate {
                s.push(
                    "ED023",
                    "environment",
                    file,
                    Warn,
                    "Duplicate keys. Last assignment used.",
                    file,
                );
            }
            if template {
                for (k, empty) in parsed.empty {
                    if !empty {
                        defaults.insert(k.clone());
                    }
                    wanted.insert(k, file);
                }
            } else {
                has_file = true;
                for (key, empty) in parsed.empty {
                    available.insert(key, (empty, file));
                }
            }
        }
    }
    for (key, (empty, file)) in &available {
        if *empty {
            wanted.entry(key.clone()).or_insert(*file);
        }
    }
    for key in config.required.iter().chain(&config.optional) {
        wanted.insert(key.clone(), "config");
    }
    if !has_file && !wanted.is_empty() {
        s.push(
            "ED020",
            "environment",
            ".env",
            Info,
            "No local value file. Checking process variables.",
            ".",
        );
    }
    for (k, source) in wanted {
        let process = std::env::var_os(&k);
        let empty = process
            .as_ref()
            .map(|v| v.is_empty())
            .or_else(|| available.get(&k).map(|(empty, _)| *empty));
        let severity = if uncertain && process.is_none() {
            Unknown
        } else if config.required.contains(&k) {
            Fail
        } else if config.optional.contains(&k) {
            Info
        } else {
            Warn
        };
        let (code, status, detail) = match empty {
            None if defaults.contains(&k) && severity == Warn => (
                "ED021",
                severity,
                "Missing locally. Check whether the template example is a usable default.",
            ),
            None => ("ED021", severity, "Missing."),
            Some(true) => ("ED022", severity, "Empty."),
            Some(false) => (
                "ED024",
                Pass,
                if process.is_some() {
                    "Present in process environment."
                } else {
                    "Present in local file."
                },
            ),
        };
        // Template and configured keys only. Unlisted local keys stay local.
        if source == "config" || templates_source(source, config) {
            let policy = if config.required.contains(&k) {
                Policy::Required
            } else if config.optional.contains(&k) {
                Policy::Optional
            } else {
                Policy::Advisory
            };
            let state = if uncertain && process.is_none() {
                State::Unknown
            } else {
                match empty {
                    None => State::Missing,
                    Some(true) => State::Empty,
                    Some(false) => State::Present,
                }
            };
            s.project
                .facts
                .push(Fact::new(Group::Environment, &k, state, policy));
        }
        let d = s.push(code, "environment", &k, status, detail, source);
        if !matches!(status, Pass | Info) {
            d.suggestion = Some("Review missing or empty names and supply needed values securely.")
        }
    }
    compose
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dotenv_syntax() {
        let parsed = parse(
            "\u{feff} # settings\r\n export A=\"a=b\" # ok\r\nB=''\nC=\nD='a\nHIDDEN=x\nb'\nE=1\nE= # comment",
        );
        assert!(!parsed.malformed);
        assert!(parsed.duplicate);
        assert_eq!(
            parsed.empty.into_values().collect::<Vec<_>>(),
            [false, true, true, false, true]
        );
    }
    #[test]
    fn malformed_quote_never_exposes_following_lines() {
        let parsed = parse("A=\"secret\nPRIVATE=bad");
        assert!(parsed.malformed && parsed.empty.is_empty());
    }
}
