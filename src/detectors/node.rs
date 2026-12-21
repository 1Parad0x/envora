use super::*;
use crate::snapshot::{Fact, Group, Policy, State};
use crate::{discovery::regular_dir, model::clean};
use serde_json::Value;

const MANAGERS: [(&str, &[&str]); 4] = [
    ("npm", &["package-lock.json", "npm-shrinkwrap.json"]),
    ("pnpm", &["pnpm-lock.yaml"]),
    ("yarn", &["yarn.lock"]),
    ("bun", &["bun.lock", "bun.lockb"]),
];

impl Context<'_> {
    pub(super) fn node(&mut self, s: &mut Scope, mut reqs: Vec<Requirement>) {
        let mut manager = None;
        let mut manager_reqs = Vec::new();
        let mut deps = false;
        let file = "package.json";
        if let Some(raw) = read(self.dir, file, s) {
            if let Ok(data) = serde_json::from_str::<Value>(&raw)
                && data.is_object()
            {
                if let Some(name) = data["name"].as_str().filter(|n| !n.trim().is_empty()) {
                    s.project.name = clean(name)
                }
                if let Some(scripts) = data["scripts"].as_object() {
                    s.push(
                        "ED004",
                        "project",
                        "Scripts",
                        Info,
                        &format!("{} declared. None executed.", scripts.len()),
                        file,
                    );
                }
                if data.get("workspaces").is_some() {
                    s.push(
                        "ED004",
                        "project",
                        "Workspaces",
                        Info,
                        "Workspace declaration found.",
                        file,
                    );
                }
                if let Some(v) = data["engines"].get("node") {
                    reqs.push(Requirement::node(file, v.as_str().unwrap_or("")))
                }
                if let Some(value) = data.get("packageManager") {
                    let spec = value.as_str().unwrap_or_default();
                    let (key, version) = spec.split_once('@').unwrap_or((spec, ""));
                    manager = MANAGERS.iter().map(|m| m.0).find(|m| *m == key);
                    if manager.is_none() {
                        s.issue(file, "Unsupported package manager declaration.")
                    } else if !version.is_empty() {
                        manager_reqs.push(Requirement::node(
                            file,
                            version.split('+').next().unwrap_or(""),
                        ))
                    }
                }
                if let Some(v) = data["engines"].get("npm")
                    && manager.unwrap_or("npm") == "npm"
                {
                    manager.get_or_insert("npm");
                    manager_reqs.push(Requirement::node(file, v.as_str().unwrap_or("")));
                }
                deps = ["dependencies", "devDependencies", "optionalDependencies"]
                    .iter()
                    .any(|k| data[k].as_object().is_some_and(|o| !o.is_empty()));
            } else {
                s.issue(
                    file,
                    "Invalid JSON or non-object manifest. Check package.json.",
                )
            }
        }
        for f in [".nvmrc", ".node-version"] {
            if let Some(v) = read(self.dir, f, s) {
                reqs.push(Requirement::node(f, &v))
            }
        }
        if let Some(configured) = self.config.project.package_manager.as_deref() {
            if manager.is_some_and(|m| m != configured) {
                s.push(
                    "ED011",
                    "manager",
                    "packageManager",
                    Warn,
                    "Configuration overrides a different manifest manager.",
                    "config, package.json",
                );
                manager_reqs.clear();
            }
            manager = MANAGERS.iter().map(|m| m.0).find(|m| *m == configured);
        }
        let locks: Vec<_> = MANAGERS
            .iter()
            .filter(|(_, files)| files.iter().any(|f| self.has(f)))
            .map(|m| m.0)
            .collect();
        if locks.len() > 1 || manager.is_some_and(|m| locks.iter().any(|l| *l != m)) {
            s.push(
                "ED011",
                "manager",
                "Lockfiles",
                Warn,
                &format!("Inconsistent managers. Locks for {}.", locks.join(", ")),
                ".",
            )
            .suggestion = Some("Confirm the intended package manager before installing.");
        }
        let chosen = manager.or_else(|| {
            if locks.len() == 1 {
                locks.first().copied()
            } else if locks.is_empty() && self.has(".yarnrc.yml") {
                Some("yarn")
            } else if locks.is_empty() && self.has("pnpm-workspace.yaml") {
                Some("pnpm")
            } else {
                None
            }
        });
        let runtime = self.probes.get("node");
        let missing = runtime == Probe::Absent;
        evaluate(s, "Node.js", runtime, &reqs, false, true);
        if missing {
            if let Some(m) = chosen {
                let mut manager_fact =
                    Fact::tool(Group::Managers, m, &Probe::Disabled, manager.is_some());
                manager_fact.requirements = manager_reqs.iter().map(|r| r.text.clone()).collect();
                manager_fact.requirements.sort();
                manager_fact.requirements.dedup();
                s.project.facts.push(manager_fact);
            }
        } else if let Some(m) = chosen {
            evaluate(
                s,
                m,
                self.probes.get(m),
                &manager_reqs,
                true,
                manager.is_some(),
            )
        }
        if deps {
            let hoisted = self.root != self.dir
                && (regular_dir(&self.root.join("node_modules"))
                    || self
                        .root
                        .join(".pnp.cjs")
                        .symlink_metadata()
                        .is_ok_and(|m| m.is_file() && !crate::discovery::linked(&m)));
            let local =
                regular_dir(&self.dir.join("node_modules")) || regular_dir(&self.dir.join(".pnpm"));
            let pnp = self
                .dir
                .join(".pnp.cjs")
                .symlink_metadata()
                .is_ok_and(|m| m.is_file() && !crate::discovery::linked(&m));
            let state = if pnp {
                State::Pnp
            } else if local {
                State::Local
            } else if hoisted {
                State::Hoisted
            } else {
                State::Missing
            };
            s.project.facts.push(Fact::new(
                Group::Dependencies,
                "node",
                state,
                Policy::Advisory,
            ));
            if missing {
                return;
            }
            let installed = state != State::Missing;
            let d = s.push(
                "ED012",
                "dependencies",
                "Packages",
                if installed { Info } else { Warn },
                if state == State::Hoisted {
                    "Root installation marker found. Membership unverified."
                } else if installed {
                    "Installation marker found."
                } else {
                    "No local installation marker. Dependencies may be hoisted."
                },
                file,
            );
            if !installed {
                d.suggestion = Some(match chosen {
                    Some("npm") if locks.contains(&"npm") => {
                        "In a trusted checkout, review and run npm ci."
                    }
                    Some("npm") => "In a trusted checkout, review and run npm install.",
                    Some("yarn") => "In a trusted checkout, review and run yarn install.",
                    Some("pnpm") => "In a trusted checkout, review and run pnpm install.",
                    Some("bun") => "In a trusted checkout, review and run bun install.",
                    _ => {
                        "Check the workspace root and follow the project's trusted installation instructions."
                    }
                })
            }
        }
    }
}
