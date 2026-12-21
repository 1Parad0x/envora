//! Comparison is pure. File loading and live collection belong to the CLI.
use crate::{
    cli::{Category, Cli},
    snapshot::{Fact, Group, Policy, Snapshot, State},
};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Serialize, Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Blocker,
    Warning,
    Incomparable,
    Informational,
}
use Severity::*;

#[derive(Serialize)]
pub struct Difference {
    pub scope: String,
    pub category: &'static str,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baseline_check: Option<Fact>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_check: Option<Fact>,
    pub before: Option<String>,
    pub after: Option<String>,
    pub severity: Severity,
    pub reason: &'static str,
    pub suggestion: Option<&'static str>,
}

#[derive(Default, Serialize)]
pub struct Counts {
    pub differences: usize,
    pub blockers: usize,
    pub warnings: usize,
    pub informational: usize,
    pub incomparable: usize,
    pub unchanged: usize,
}
#[derive(Serialize)]
pub struct Comparison {
    pub schema_version: u8,
    pub kind: &'static str,
    pub baseline: &'static str,
    pub target: &'static str,
    pub identity_notice: &'static str,
    pub summary: Counts,
    pub differences: Vec<Difference>,
}

impl Comparison {
    pub fn exit(&self, strict: bool) -> u8 {
        u8::from(self.summary.blockers != 0 || strict && !self.differences.is_empty())
    }
    fn add(&mut self, change: Difference) {
        match change.severity {
            Blocker => self.summary.blockers += 1,
            Warning => self.summary.warnings += 1,
            Incomparable => self.summary.incomparable += 1,
            Informational => self.summary.informational += 1,
        }
        if change.severity != Incomparable {
            self.summary.differences += 1
        }
        self.differences.push(change);
    }
    fn context(
        &mut self,
        scope: &str,
        name: &str,
        values: (Option<String>, Option<String>),
        severity: Severity,
        reason: &'static str,
    ) {
        self.add(Difference {
            scope: scope.into(),
            category: if name == "OS" || name == "Architecture" {
                "platform"
            } else {
                "project"
            },
            name: name.into(),
            baseline_check: None,
            target_check: None,
            before: values.0,
            after: values.1,
            severity,
            reason,
            suggestion: None,
        });
    }
}

fn describe(f: &Fact) -> String {
    use State::*;
    let label = match f.state {
        Available => f.version.as_deref().unwrap_or("Available"),
        Missing => "Missing",
        Present => "Present",
        Empty => "Empty",
        Local => "Local marker",
        Hoisted => "Root marker",
        Pnp => "Plug'n'Play",
        Reachable => "Reachable",
        Refused => "Refused",
        Unavailable => "Unavailable",
        Unknown => "Unknown",
        Disabled => "Disabled",
    };
    let mut result = label.to_owned();
    if !f.requirements.is_empty() {
        result += &format!(" (requires {})", f.requirements.join(" and "))
    }
    if f.incompatible() {
        result += " [incompatible]"
    }
    result += match f.policy {
        Policy::Set => " [must be set]",
        Policy::Optional => " [optional]",
        Policy::Free => " [expected free]",
        Policy::Advisory => " [advisory]",
        Policy::Observe => " [observed]",
        Policy::Required if f.requirements.is_empty() => " [required]",
        _ => "",
    };
    result
}

fn problem(f: &Fact) -> bool {
    matches!(
        f.state,
        State::Missing | State::Refused | State::Unavailable
    ) || f.state == State::Empty && f.policy != Policy::Set
        || f.incompatible()
        || f.policy == Policy::Free && f.state == State::Reachable
}

type Verdict = (Severity, &'static str, Option<&'static str>);
fn classify(old: Option<&Fact>, new: Option<&Fact>, same_stack: bool) -> Option<Verdict> {
    if [old, new].into_iter().flatten().any(Fact::incomplete) {
        return Some((
            Incomparable,
            "Disabled, unavailable or unsupported check.",
            None,
        ));
    }
    let (Some(a), Some(b)) = (old, new) else {
        return Some((
            Warning,
            "Only one snapshot records this check. Verify the project and scan options.",
            None,
        ));
    };
    if a == b {
        return None;
    }
    if a.requirements != b.requirements || a.policy != b.policy {
        return Some((
            Warning,
            "The requirement changed. Verify both checkouts before attributing this to the environment.",
            Some("Compare manifests and project configuration."),
        ));
    }
    if !same_stack {
        return Some((
            Warning,
            "Different project evidence. Verify scope identity first.",
            None,
        ));
    }
    if problem(b) && (!problem(a) || a.state != b.state) {
        let severity = match b.policy {
            Policy::Required | Policy::Set => Blocker,
            Policy::Advisory | Policy::Free => Warning,
            Policy::Optional | Policy::Observe => Informational,
        };
        let (reason, action) = match b.category {
            Group::Runtimes | Group::Managers if b.incompatible() => (
                "Target version violates the requirement.",
                "Select a version that satisfies the declared range.",
            ),
            Group::Runtimes => (
                "Runtime missing from target PATH.",
                "Install or activate the required runtime.",
            ),
            Group::Managers => (
                "Manager missing from target PATH.",
                "Check the selected package manager and PATH.",
            ),
            Group::Dependencies => (
                "Installation marker no longer detected.",
                "Review the workspace installation layout.",
            ),
            Group::Environment => (
                "Variable is absent or empty on the target.",
                "Supply required settings through a trusted channel.",
            ),
            Group::Services => (
                "Target refused the local TCP connection.",
                "Check local startup and published service ports.",
            ),
            Group::Ports => (
                "Local listener state changed.",
                "Check for a running instance and the intended port.",
            ),
            Group::Docker => (
                "Docker availability changed.",
                "Check the Docker installation and local service.",
            ),
        };
        return Some((
            severity,
            reason,
            (severity != Informational).then_some(action),
        ));
    }
    if a.version != b.version && a.state == State::Available && b.state == State::Available {
        if a.version.is_none() || b.version.is_none() {
            return Some((
                Incomparable,
                "One tool version could not be measured.",
                None,
            ));
        }
        if !a.requirements.is_empty() && !a.incompatible() && !b.incompatible() {
            return Some((
                Informational,
                "Both versions satisfy the requirement.",
                None,
            ));
        }
    }
    Some((Informational, "Recorded state changed.", None))
}

fn group(g: Group) -> (Category, &'static str) {
    match g {
        Group::Runtimes => (Category::Runtimes, "runtimes"),
        Group::Managers => (Category::Managers, "managers"),
        Group::Services => (Category::Services, "services"),
        Group::Ports => (Category::Ports, "ports"),
        Group::Docker => (Category::Docker, "docker"),
        Group::Dependencies => (Category::Dependencies, "dependencies"),
        Group::Environment => (Category::Environment, "environment"),
    }
}

pub fn compare(a: &Snapshot, b: &Snapshot, cli: &Cli, live: bool) -> Comparison {
    let mut out = Comparison {
        schema_version: 1,
        kind: "envora.diff",
        baseline: "First snapshot",
        target: if live {
            "Current environment"
        } else {
            "Second snapshot"
        },
        identity_notice: "Project identity is unverified. Compare the same checkout and scan options.",
        summary: Counts::default(),
        differences: vec![],
    };
    let selected = |c| (cli.only.is_empty() || cli.only.contains(&c)) && !cli.skip.contains(&c);
    if a.private != b.private {
        out.context(
            ".",
            "Privacy",
            (None, None),
            Incomparable,
            "Different privacy modes. Comparing shared public fields only.",
        );
    }
    if selected(Category::Platform)
        && let (Some(x), Some(y)) = (&a.platform, &b.platform)
    {
        for (name, old, new) in [
            ("OS", &x.os, &y.os),
            ("Architecture", &x.architecture, &y.architecture),
        ] {
            if old != new {
                out.context(
                    ".",
                    name,
                    (Some(old.clone()), Some(new.clone())),
                    Informational,
                    "Different platform. Compatibility is project-specific.",
                )
            } else {
                out.summary.unchanged += 1
            }
        }
    }
    let platform_only = cli.only == [Category::Platform];
    let compared_platform = out.summary.unchanged;
    let mut scopes = BTreeMap::new();
    for s in &a.scopes {
        scopes.entry(&s.id).or_insert((None, None)).0 = Some(s);
    }
    for s in &b.scopes {
        scopes.entry(&s.id).or_insert((None, None)).1 = Some(s);
    }
    for (id, (left, right)) in scopes {
        if (a.private || b.private) && id != "." {
            continue;
        }
        let (Some(x), Some(y)) = (left, right) else {
            out.context(
                id,
                "Scope",
                (
                    left.map(|_| "Recorded".into()),
                    right.map(|_| "Recorded".into()),
                ),
                Warning,
                "Scope only recorded on one side. Verify the project and recursion settings.",
            );
            continue;
        };
        // A missing .env file is evidence about configuration, not identity.
        let technology = |s: &&String| !matches!(s.as_str(), "config" | "environment" | "versions");
        let same_stack = x
            .stacks
            .iter()
            .filter(technology)
            .eq(y.stacks.iter().filter(technology));
        if !same_stack {
            out.context(
                id,
                "Stacks",
                (Some(x.stacks.join(", ")), Some(y.stacks.join(", "))),
                Warning,
                "Project markers differ. Check the selected project.",
            );
        }
        if x.incomplete || y.incomplete {
            out.context(
                id,
                "Evidence",
                (None, None),
                Incomparable,
                "Incomplete or conflicting project declarations.",
            );
        }
        let mut pairs = BTreeMap::new();
        for f in &x.checks {
            pairs.entry(f.key()).or_insert((None, None)).0 = Some(f)
        }
        for f in &y.checks {
            pairs.entry(f.key()).or_insert((None, None)).1 = Some(f)
        }
        for ((key, name), (old, new)) in pairs {
            let (category, label) = group(key);
            if !selected(category)
                || (a.private || b.private)
                    && matches!(key, Group::Environment | Group::Services | Group::Ports)
            {
                continue;
            }
            if let Some((severity, reason, suggestion)) =
                classify(old, new, same_stack && !x.incomplete && !y.incomplete)
            {
                out.add(Difference {
                    scope: id.to_owned(),
                    category: label,
                    name: name.into(),
                    baseline_check: old.cloned(),
                    target_check: new.cloned(),
                    before: old.map(describe),
                    after: new.map(describe),
                    severity,
                    reason,
                    suggestion,
                });
            } else {
                out.summary.unchanged += 1
            }
        }
    }
    if (out.summary.unchanged == 0 || !platform_only && out.summary.unchanged == compared_platform)
        && out.differences.is_empty()
    {
        out.context(
            ".",
            "Coverage",
            (None, None),
            Incomparable,
            "No shared checks in this selection.",
        );
    }
    out.differences.sort_by_key(|d| {
        (
            d.severity,
            match d.category {
                "runtimes" => 0,
                "managers" => 1,
                "dependencies" => 2,
                "environment" => 3,
                "docker" => 4,
                "services" => 5,
                "ports" => 6,
                _ => 7,
            },
        )
    });
    out
}
