use crate::{
    cli::Category,
    discovery::{TEMPLATES, bounded, exists},
    environment::key_valid,
};
use serde::Deserialize;
use std::{collections::BTreeMap, path::Path};

pub const FILE: &str = ".envora.toml";

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub project: Project,
    pub checks: BTreeMap<Category, bool>,
    pub runtimes: Runtimes,
    pub environment: Environment,
    pub ports: Vec<Port>,
    pub services: Vec<Service>,
    pub docker_required: bool,
}
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Project {
    pub name: Option<String>,
    pub package_manager: Option<String>,
}
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Runtimes {
    pub node: Option<String>,
    pub python: Option<String>,
    pub rust: Option<String>,
}
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Environment {
    pub required: Vec<String>,
    pub optional: Vec<String>,
    pub template: Option<String>,
    pub files: Option<Vec<String>>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Port {
    pub port: std::num::NonZeroU16,
    pub name: Option<String>,
    pub expect: Expect,
}
#[derive(Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Expect {
    Free,
    Listening,
    Observe,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Service {
    pub name: String,
    pub port: std::num::NonZeroU16,
    #[serde(default)]
    pub required: bool,
}

pub fn dotenv_name(name: &str) -> bool {
    name.len() <= 96
        && (name == ".env" || name.starts_with(".env."))
        && name != FILE
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

pub fn load(dir: &Path, custom: Option<&Path>) -> Result<Config, (u8, String)> {
    let default = dir.join(FILE);
    if custom.is_none() && !exists(&default) {
        return Ok(Config::default());
    }
    let data = bounded(custom.unwrap_or(&default)).map_err(|_| {
        (
            2,
            "Cannot safely read configuration. Check path, type and permissions.".into(),
        )
    })?;
    if data.len() > 65536 {
        return Err((2, "Configuration exceeds 64 KiB.".into()));
    }
    let c: Config = toml::from_str(&data).map_err(|e: toml::de::Error| {
        let mut msg = "Invalid configuration. Check TOML syntax, field names and types".to_string();
        if let Some(span) = e.span()
            && let Some(prefix) = data.get(..span.start)
        {
            msg += &format!(
                " at line {}, column {}",
                prefix.matches('\n').count() + 1,
                prefix.rsplit('\n').next().unwrap_or("").chars().count() + 1
            )
        }
        (2, msg + ".")
    })?;
    if let Some(manager) = c.project.package_manager.as_deref()
        && !matches!(manager, "npm" | "pnpm" | "yarn" | "bun")
    {
        return Err((
            2,
            "Unsupported project.package_manager. Choose npm, pnpm, yarn or bun.".into(),
        ));
    }
    if c.docker_required && c.checks.get(&Category::Docker) == Some(&false) {
        return Err((
            2,
            "A required Docker check cannot be disabled in the same file.".into(),
        ));
    }
    let env = &c.environment;
    let unique = |names: &[String]| {
        names
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            == names.len()
    };
    if !unique(&env.required)
        || !unique(&env.optional)
        || env.files.as_ref().is_some_and(|a| !unique(a))
        || env.required.len() + env.optional.len() > 512
        || !env
            .required
            .iter()
            .chain(&env.optional)
            .all(|k| key_valid(k))
        || env.optional.iter().any(|k| env.required.contains(k))
        || env.template.as_ref().is_some_and(|f| !dotenv_name(f))
        || env.files.as_ref().is_some_and(|files| {
            files.len() > 8
                || files.iter().any(|f| {
                    !dotenv_name(f)
                        || env.template.as_ref() == Some(f)
                        || TEMPLATES.contains(&f.as_str())
                })
        })
    {
        return Err((
            2,
            "Invalid environment configuration. Use distinct keys and local .env filenames.".into(),
        ));
    }
    if c.services.iter().any(|item| item.name.trim().is_empty())
        || c.ports
            .iter()
            .map(|p| p.port)
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            != c.ports.len()
        || c.services
            .iter()
            .map(|p| p.port)
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            != c.services.len()
    {
        return Err((
            2,
            "Use a service name and distinct ports within each list.".into(),
        ));
    }
    if c.ports.len() + c.services.len() > 32 {
        return Err((2, "Configure at most 32 local ports and services.".into()));
    }
    if c.ports
        .iter()
        .any(|p| p.expect == Expect::Free && c.services.iter().any(|s| s.port == p.port))
    {
        return Err((2, "Conflicting local port expectations.".into()));
    }
    Ok(c)
}

pub fn template() -> String {
    let mut result =
        String::from("# Envora project settings\n[environment]\nrequired = []\noptional = []\n");
    if let Some(f) = TEMPLATES.iter().find(|f| exists(Path::new(f))) {
        result += &format!("template = \"{f}\"\n");
    }
    result + "\n# [[services]]\n# name = \"PostgreSQL\"\n# port = 5432\n# required = false\n"
}
