//! Schema v1 only contains facts selected at the point of observation.
//! Never deserialize project files or diagnostic messages into this format.
use crate::{
    discovery,
    environment::key_valid,
    model::{Project, Report},
    process::Probe,
    versions::{Requirement, valid_version},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, io::ErrorKind, path::Path};

const KIND: &str = "envora.snapshot";
const LIMIT: u64 = 4 * 1024 * 1024;
type Error = (u8, String);

#[derive(Clone, Copy, Debug, Serialize, Deserialize, Eq, PartialEq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    Runtimes,
    Managers,
    Dependencies,
    Environment,
    Services,
    Ports,
    Docker,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Available,
    Missing,
    Present,
    Empty,
    Local,
    Hoisted,
    Pnp,
    Reachable,
    Refused,
    Unavailable,
    Unknown,
    Disabled,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Policy {
    Required,
    Set,
    Advisory,
    Optional,
    Free,
    Observe,
}

#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Fact {
    pub category: Group,
    pub name: String,
    pub state: State,
    pub policy: Policy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requirements: Vec<String>,
}

impl Fact {
    pub(crate) fn new(category: Group, name: &str, state: State, policy: Policy) -> Self {
        Self {
            category,
            name: name.into(),
            state,
            policy,
            version: None,
            requirements: vec![],
        }
    }
    pub(crate) fn tool(category: Group, name: &str, probe: &Probe, required: bool) -> Self {
        use State::*;
        let state = match probe {
            Probe::Disabled => Disabled,
            Probe::Absent => Missing,
            Probe::Version(_) | Probe::Present => Available,
            _ => Unknown,
        };
        let mut fact = Self::new(
            category,
            name,
            state,
            if required {
                Policy::Required
            } else {
                Policy::Advisory
            },
        );
        if let Probe::Version(version) = probe {
            fact.version = Some(version.clone())
        }
        fact
    }
    pub fn key(&self) -> (Group, &str) {
        (self.category, &self.name)
    }
    fn rule(&self, raw: &str) -> Requirement {
        match self.name.as_str() {
            "rustc" => match raw.strip_prefix(">=") {
                Some(v) => Requirement::rust("", v, false),
                None => Requirement::rust("", raw, true),
            },
            "python" => Requirement::python("", raw, false),
            _ => Requirement::node("", raw),
        }
    }
    pub fn incompatible(&self) -> bool {
        self.version.as_ref().is_some_and(|version| {
            self.requirements
                .iter()
                .any(|r| self.rule(r).matches(version) == Some(false))
        })
    }
    pub fn incomplete(&self) -> bool {
        matches!(self.state, State::Unknown | State::Disabled)
            || self.state == State::Available
                && !self.requirements.is_empty()
                && (self.version.is_none() || self.requirements.iter().any(|r| r == "unsupported"))
    }

    fn valid(&self) -> bool {
        use Group::*;
        use Policy::*;
        use State::*;
        let name = self.name.as_str();
        let state = self.state;
        let unknown = matches!(state, Unknown | Disabled);
        let tool = matches!(self.category, Runtimes | Managers)
            || self.category == Docker && name == "docker";
        if self
            .version
            .as_ref()
            .is_some_and(|v| !tool || state != Available || !valid_version(name, v))
            || self.requirements.len() > 80
            || !self.requirements.is_empty() && !matches!(self.category, Runtimes | Managers)
            || self
                .requirements
                .iter()
                .any(|r| r.len() > 160 || self.rule(r).text != *r)
        {
            return false;
        }
        if tool
            && (!matches!(self.policy, Required | Advisory)
                || !(unknown || matches!(state, Available | Missing)))
        {
            return false;
        }
        match self.category {
            Runtimes => matches!(name, "node" | "python" | "rustc" | "rustup"),
            Managers => matches!(
                name,
                "npm" | "pnpm" | "yarn" | "bun" | "cargo" | "poetry" | "uv" | "pipenv"
            ),
            Docker => {
                name == "docker"
                    || name == "daemon"
                        && matches!(self.policy, Required | Advisory)
                        && (unknown || matches!(state, Reachable | Unavailable))
            }
            Dependencies => {
                matches!(name, "node" | "venv")
                    && matches!(self.policy, Advisory | Optional)
                    && (unknown || matches!(state, Local | Hoisted | Pnp | Missing))
            }
            Environment => {
                key_valid(name.strip_prefix("compose.").unwrap_or(name))
                    && matches!(self.policy, Required | Advisory | Optional | Set)
                    && (unknown || matches!(state, Present | Empty | Missing))
            }
            Ports | Services => {
                let Some((kind, port)) = name.split_once(':') else {
                    return false;
                };
                let Ok(portnum) = port.parse::<std::num::NonZeroU16>() else {
                    return false;
                };
                let kind = kind
                    .strip_suffix("-v4")
                    .or_else(|| kind.strip_suffix("-v6"))
                    .unwrap_or(kind);
                crate::network::service_type(kind) == kind
                    && (self.category == Services || kind == "tcp")
                    && portnum.to_string() == port
                    && matches!(self.policy, Required | Advisory | Free | Observe)
                    && (unknown || matches!(state, Reachable | Refused))
            }
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Platform {
    pub os: String,
    pub architecture: String,
}
#[derive(Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SnapshotScope {
    pub id: String,
    pub stacks: Vec<String>,
    pub incomplete: bool,
    pub checks: Vec<Fact>,
}
#[derive(Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub schema_version: u8,
    pub kind: String,
    pub envora_version: String,
    pub private: bool,
    pub recursive: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub platform: Option<Platform>,
    pub scopes: Vec<SnapshotScope>,
}

fn invalid(reason: &str) -> Error {
    (2, format!("Invalid snapshot. {reason}"))
}

// FNV-1a is a stable join key for a relative directory only. This is not
// anonymization. Never include a project label, environment key or value.
fn scope_id(path: &str) -> String {
    if path == "." {
        return ".".into();
    }
    let id = path.bytes().fold(0xcbf29ce484222325u64, |acc, b| {
        (acc ^ u64::from(b)).wrapping_mul(0x100000001b3)
    });
    format!("member-{id:016x}")
}

impl Snapshot {
    pub fn collect(report: Report, private: bool, recursive: bool) -> Result<Self, Error> {
        if report.exit(false) == 3 {
            return Err((
                3,
                "No supported project to capture. Select an explicit root or use --recursive."
                    .into(),
            ));
        }
        let incomplete: BTreeSet<_> = report
            .diagnostics
            .iter()
            .filter(|d| {
                matches!(
                    d.code,
                    "ED050" | "ED052" | "ED063" | "ED025" | "ED003" | "ED011"
                ) || d.category == "project" && d.code == "ED061"
            })
            .map(|d| d.scope.as_str())
            .collect();
        let mut scopes = Vec::new();
        for Project {
            scope,
            stacks,
            mut facts,
            ..
        } in std::iter::once(report.project).chain(report.members)
        {
            if private && scope != "." {
                continue;
            }
            if private {
                facts.retain(|f| {
                    !matches!(
                        f.category,
                        Group::Environment | Group::Ports | Group::Services
                    )
                })
            }
            facts.sort_by(|a, b| a.key().cmp(&b.key()));
            // The same declared endpoint can appear in both config and Compose.
            // Retain the strongest explicit policy for a shared observation.
            let mut merged: Vec<Fact> = Vec::new();
            for fact in facts {
                if let Some(last) = merged.last_mut()
                    && last.key() == fact.key()
                {
                    if fact.policy == Policy::Required || last.policy == Policy::Observe {
                        *last = fact
                    }
                } else {
                    merged.push(fact)
                }
            }
            scopes.push(SnapshotScope {
                id: scope_id(&scope),
                stacks: stacks.into_iter().map(str::to_owned).collect(),
                incomplete: incomplete.contains(scope.as_str()),
                checks: merged,
            });
        }
        let mut result = Self {
            schema_version: 1,
            kind: KIND.into(),
            envora_version: env!("CARGO_PKG_VERSION").into(),
            private,
            recursive,
            platform: (!private).then(|| Platform {
                os: std::env::consts::OS.into(),
                architecture: std::env::consts::ARCH.into(),
            }),
            scopes,
        };
        result.validate().map_err(|_| {
            (
                3,
                "Unable to normalize this scan. Try a smaller project scope.".into(),
            )
        })?;
        Ok(result)
    }
    pub fn encode(&self) -> Result<String, Error> {
        let out = serde_json::to_string_pretty(self)
            .map_err(|_| (3, "Cannot encode snapshot.".into()))?
            + "\n";
        if out.len() as u64 > LIMIT {
            return Err((3, "Snapshot exceeds 4 MiB. Select a smaller scope.".into()));
        }
        Ok(out)
    }
    pub fn read(path: &Path) -> Result<Self, Error> {
        let raw = discovery::bounded_to(path, LIMIT).map_err(|e| match e.kind() {
            ErrorKind::InvalidData => invalid("Use a regular UTF-8 file of at most 4 MiB."),
            ErrorKind::NotFound => (
                3,
                "Snapshot file not found. Check the supplied path.".into(),
            ),
            _ => (
                3,
                "Cannot open snapshot. Check permissions and file type.".into(),
            ),
        })?;
        if raw.trim().is_empty() {
            return Err(invalid("The file is empty."));
        }
        let mut data: Self = serde_json::from_str(&raw).map_err(|_| {
            invalid("Expected complete Envora snapshot JSON with valid field types.")
        })?;
        data.validate()?;
        Ok(data)
    }
    fn validate(&mut self) -> Result<(), Error> {
        if self.kind != KIND {
            return Err(invalid("Expected kind envora.snapshot."));
        }
        if self.schema_version != 1 {
            return Err(invalid("Unsupported schema version. Expected version 1."));
        }
        if !valid_version("envora", &self.envora_version) || self.private != self.platform.is_none()
        {
            return Err(invalid("Check producer version and privacy fields."));
        }
        if let Some(p) = &self.platform
            && (!matches!(
                p.os.as_str(),
                "windows"
                    | "macos"
                    | "linux"
                    | "freebsd"
                    | "openbsd"
                    | "netbsd"
                    | "android"
                    | "ios"
                    | "dragonfly"
                    | "illumos"
                    | "solaris"
            ) || !matches!(
                p.architecture.as_str(),
                "x86_64"
                    | "x86"
                    | "aarch64"
                    | "arm"
                    | "riscv64"
                    | "loongarch64"
                    | "powerpc64"
                    | "s390x"
            ))
        {
            return Err(invalid("Unsupported platform identifier."));
        }
        self.scopes.sort_by(|a, b| a.id.cmp(&b.id));
        if self.scopes.len() > 129
            || self.scopes.first().is_none_or(|s| s.id != ".")
            || (self.private || !self.recursive) && self.scopes.len() != 1
            || self.scopes.windows(2).any(|s| s[0].id == s[1].id)
        {
            return Err(invalid(
                "Duplicate, missing or inconsistent project scopes.",
            ));
        }
        for s in &mut self.scopes {
            if s.id != "."
                && !s.id.strip_prefix("member-").is_some_and(|id| {
                    id.len() == 16
                        && id
                            .bytes()
                            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                })
            {
                return Err(invalid("Invalid member ID."));
            }
            s.stacks.sort();
            if s.stacks.windows(2).any(|a| a[0] == a[1])
                || s.stacks
                    .iter()
                    .any(|v| !discovery::GROUPS.iter().any(|g| g.0 == v))
            {
                return Err(invalid("Invalid or duplicate stack."));
            }
            s.checks.sort_by(|a, b| a.key().cmp(&b.key()));
            if s.checks.windows(2).any(|a| a[0].key() == a[1].key()) {
                return Err(invalid("Duplicate check identifier."));
            }
            for fact in &mut s.checks {
                fact.requirements.sort();
                if !fact.valid()
                    || self.private
                        && matches!(
                            fact.category,
                            Group::Environment | Group::Ports | Group::Services
                        )
                    || fact.requirements.windows(2).any(|a| a[0] == a[1])
                {
                    return Err(invalid("Unsupported, duplicate or unsafe check data."));
                }
            }
        }
        Ok(())
    }
}
