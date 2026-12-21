use super::*;
use crate::discovery::regular_dir;
use crate::snapshot::{Fact, Group, Policy, State};

impl Context<'_> {
    pub(super) fn python(&mut self, s: &mut Scope, mut reqs: Vec<Requirement>) {
        let managers = ["uv.lock", "poetry.lock", "Pipfile.lock"]
            .into_iter()
            .filter(|f| self.has(f))
            .count();
        if managers > 1 {
            s.push(
                "ED011",
                "manager",
                "Python locks",
                Warn,
                "Multiple Python lockfile formats in this directory.",
                ".",
            )
            .suggestion = Some("Confirm the intended Python installer.");
        }
        let file = "pyproject.toml";
        if let Some(data) = self.toml(file, s) {
            if !s.project.stacks.contains(&"node")
                && let Some(name) = data
                    .get("project")
                    .and_then(|p| p.get("name"))
                    .and_then(|v| v.as_str())
                    .filter(|n| !n.trim().is_empty())
            {
                s.project.name = crate::model::clean(name)
            }
            if let Some(v) = data.get("project").and_then(|v| v.get("requires-python")) {
                reqs.push(Requirement::python(file, v.as_str().unwrap_or(""), false))
            }
            if let Some(v) = data
                .get("tool")
                .and_then(|v| v.get("poetry"))
                .and_then(|v| v.get("dependencies"))
                .and_then(|v| v.get("python"))
            {
                reqs.push(Requirement::python(file, v.as_str().unwrap_or(""), false))
            }
        }
        if let Some(ver) = read(self.dir, ".python-version", s) {
            reqs.push(Requirement::python(".python-version", &ver, true))
        }
        let runtime = self.probes.get("python3");
        let missing = runtime == Probe::Absent;
        evaluate(s, "Python", runtime, &reqs, false, true);
        let active = std::env::var_os("VIRTUAL_ENV").map(std::path::PathBuf::from);
        let local = [".venv", "venv"]
            .into_iter()
            .map(|p| self.dir.join(p))
            .find(|p| regular_dir(p));
        s.project.facts.push(Fact::new(
            Group::Dependencies,
            "venv",
            if local.is_some() {
                State::Local
            } else {
                State::Missing
            },
            Policy::Optional,
        ));
        let message = match (&local, &active) {
            (Some(p), Some(v)) if p == v => "Project environment selected via VIRTUAL_ENV.",
            (_, Some(_)) => "VIRTUAL_ENV is set outside the detected project environment.",
            (Some(_), None) => "Local directory found. Activation unconfirmed.",
            _ => "No local virtual environment detected.",
        };
        let d = s.push("ED013", "dependencies", "Python venv", Info, message, ".");
        if !missing && active.is_none() && local.is_none() {
            d.suggestion = Some(if self.has("uv.lock") {
                "In a trusted checkout, review and run uv sync."
            } else if self.has("poetry.lock") {
                "In a trusted checkout, review and run poetry install."
            } else if cfg!(windows) {
                "Consider python -m venv .venv in a trusted checkout."
            } else {
                "Consider python3 -m venv .venv in a trusted checkout."
            });
        }
        if !missing {
            for (file, name) in [
                ("poetry.lock", "poetry"),
                ("uv.lock", "uv"),
                ("Pipfile", "pipenv"),
            ] {
                if self.has(file) {
                    evaluate(s, name, self.probes.get(name), &[], true, false)
                }
            }
        }
    }
}
