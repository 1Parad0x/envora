mod node;
mod python;
mod rust;

use crate::{
    cli::{Category, Cli},
    discovery::{exists, read},
    model::{Scope, Status::*},
    process::{Probe, Probes},
    versions::{Requirement, evaluate},
};
use std::path::Path;

pub struct Context<'a> {
    pub dir: &'a Path,
    pub root: &'a Path,
    pub config: &'a crate::config::Config,
    pub cli: &'a Cli,
    pub probes: &'a mut Probes,
}
impl Context<'_> {
    fn has(&self, file: &str) -> bool {
        exists(&self.dir.join(file))
    }
    fn toml(&self, file: &str, s: &mut Scope) -> Option<toml::Value> {
        let text = read(self.dir, file, s)?;
        toml::from_str(&text)
            .map_err(|_| s.issue(file, "Invalid TOML. Check the manifest syntax."))
            .ok()
    }
    pub fn detect(&mut self, s: &mut Scope) {
        let mut versions = Vec::new();
        if let Some(data) = read(self.dir, ".tool-versions", s) {
            for line in data.lines().take(64) {
                let mut fields = line.split_whitespace();
                if let (Some(k), Some(v)) = (fields.next(), fields.next()) {
                    let value = if fields.next().is_some_and(|t| !t.starts_with('#')) {
                        ""
                    } else {
                        v
                    };
                    versions.push((k.to_owned(), value.to_owned(), ".tool-versions"));
                }
            }
        }
        for file in [".mise.toml", "mise.toml"] {
            if let Some(data) = self.toml(file, s)
                && let Some(tools) = data.get("tools").and_then(|v| v.as_table())
            {
                for (k, v) in tools.iter().take(64) {
                    versions.push((k.clone(), v.as_str().unwrap_or("").into(), file));
                }
            }
        }
        let (mut n, mut p, mut r) = (Vec::new(), Vec::new(), Vec::new());
        for (k, v, f) in versions {
            match k.as_str() {
                "node" | "nodejs" => {
                    s.stack("node");
                    n.push(Requirement::node(f, &v))
                }
                "python" => {
                    s.stack("python");
                    p.push(Requirement::python(f, &v, true))
                }
                "rust" => {
                    s.stack("rust");
                    r.push(Requirement::rust(f, &v, true))
                }
                _ => {}
            }
        }
        if let Some(spec) = &self.config.runtimes.node {
            s.stack("node");
            n.push(Requirement::node("config", spec));
        }
        if self.config.project.package_manager.is_some() {
            s.stack("node")
        }
        if self.cli.enabled(Category::Node, self.config) && s.project.stacks.contains(&"node") {
            self.node(s, n)
        }
        if let Some(spec) = &self.config.runtimes.python {
            s.stack("python");
            p.push(Requirement::python("config", spec, false));
        }
        if self.cli.enabled(Category::Python, self.config) && s.project.stacks.contains(&"python") {
            self.python(s, p)
        }
        if let Some(spec) = &self.config.runtimes.rust {
            s.stack("rust");
            r.push(Requirement::rust("config", spec, false));
        }
        if self.cli.enabled(Category::Rust, self.config) && s.project.stacks.contains(&"rust") {
            self.rust(s, r)
        }
    }
}
