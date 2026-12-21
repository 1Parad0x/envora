use crate::{
    cli::{Action, Category, Cli},
    config::{self, Config, Expect},
    detectors::Context,
    discovery::{self, GROUPS, exists},
    docker::{Compose, Docker},
    environment,
    model::{Report, Scope, Status::*, clean},
    network::{Endpoint, Family, Local, service_type},
    process::Probes,
};
use std::path::Path;

struct Scan<'a> {
    root: &'a Path,
    cli: &'a Cli,
    probes: Probes,
    local: Local,
    docker: Docker,
}
impl Scan<'_> {
    fn scope(&mut self, dir: &Path, c: Config) -> Scope {
        let mut s = Scope::default();
        let name = dir.file_name().unwrap_or_default().to_string_lossy();
        s.project.name = clean(if name.is_empty() { "project" } else { &name });
        s.project.scope = if dir == self.root {
            ".".into()
        } else {
            clean(
                &dir.strip_prefix(self.root)
                    .unwrap_or(dir)
                    .to_string_lossy()
                    .replace('\\', "/"),
            )
        };
        let detect = matches!(self.cli.command, Some(Action::Detect { .. }));
        for &(stack, files) in GROUPS {
            for &file in files {
                if exists(&dir.join(file)) {
                    s.stack(stack);
                    if detect
                        || self.cli.only.is_empty()
                            && matches!(self.cli.command, None | Some(Action::Check { .. }))
                            && matches!(stack, "go" | "java" | "php" | "ruby")
                    {
                        s.push(
                            "ED004",
                            "project",
                            stack,
                            Info,
                            "Marker found. Static detection only.",
                            file,
                        );
                    }
                }
            }
        }
        if dir == self.root && self.cli.config.is_some() {
            s.stack("config")
        }
        if detect {
            if let Some(name) = c.project.name.filter(|n| !n.trim().is_empty()) {
                s.project.name = clean(&name)
            }
            return s;
        }
        Context {
            dir,
            root: self.root,
            cli: self.cli,
            config: &c,
            probes: &mut self.probes,
        }
        .detect(&mut s);
        if let Some(name) = c.project.name.as_ref().filter(|n| !n.trim().is_empty()) {
            s.project.name = clean(name)
        }
        let env = self.cli.enabled(Category::Environment, &c);
        let ports = self.cli.enabled(Category::Ports, &c);
        let docker = self.cli.enabled(Category::Docker, &c);
        let compose_env = if env {
            environment::check(dir, &mut s, &c.environment)
        } else {
            None
        };
        if ports {
            for p in &c.ports {
                self.local.check(
                    &mut s,
                    Endpoint {
                        family: Family::Both,
                        service: None,
                        name: p.name.as_deref().unwrap_or("TCP"),
                        port: p.port.get(),
                        expect: p.expect,
                        required: true,
                        source: "config",
                    },
                );
            }
            for p in &c.services {
                self.local.check(
                    &mut s,
                    Endpoint {
                        family: Family::Both,
                        service: Some(service_type(&p.name)),
                        name: &p.name,
                        port: p.port.get(),
                        expect: Expect::Listening,
                        required: p.required,
                        source: "config",
                    },
                );
            }
        }
        if c.docker_required {
            s.stack("docker")
        }
        if s.project.stacks.contains(&"docker") {
            if docker {
                self.docker.tools(
                    dir,
                    &mut s,
                    &mut self.probes,
                    self.cli.no_network,
                    c.docker_required,
                );
            }
            if (docker || ports || env)
                && !self.cli.skip.contains(&Category::Docker)
                && discovery::COMPOSE.iter().any(|f| exists(&dir.join(f)))
            {
                let vars = compose_env.unwrap_or_else(|| environment::compose_env(dir, &mut s));
                Compose {
                    local: &mut self.local,
                    env: &vars,
                    docker,
                    ports,
                    environment: env,
                }
                .inspect(dir, &mut s);
                // A Compose operator determines whether an empty local assignment
                // is usable. Suppress the generic hint for those same keys.
                let compose_keys: std::collections::BTreeSet<_> = s
                    .diagnostics
                    .iter()
                    .filter(|d| {
                        d.category == "environment"
                            && discovery::COMPOSE.contains(&d.source.as_str())
                    })
                    .map(|d| d.name.clone())
                    .collect();
                s.diagnostics.retain(|d| {
                    !(d.code == "ED022"
                        && d.source.starts_with(".env")
                        && !discovery::TEMPLATES.contains(&d.source.as_str())
                        && c.environment.template.as_ref() != Some(&d.source)
                        && compose_keys.contains(&d.name))
                });
            }
        }
        if !s.project.stacks.is_empty() && s.diagnostics.is_empty() {
            s.push(
                "ED004",
                "project",
                "Checks",
                Skip,
                "No checks apply to this selection.",
                ".",
            );
        }
        s
    }
}

pub fn scan(cli: &Cli, explicit: Option<&Path>) -> Result<Report, (u8, String)> {
    let mut local = Local::new(cli.no_network);
    if let Some(Action::Port { port }) = cli.command {
        let mut s = Scope::default();
        s.project.name = "Loopback".into();
        s.project.scope = ".".into();
        local.check(
            &mut s,
            Endpoint {
                family: Family::Both,
                service: None,
                name: "TCP",
                port: port.get(),
                expect: Expect::Observe,
                required: false,
                source: "CLI",
            },
        );
        return Ok(Report::new(s, vec![]));
    }
    let root = discovery::root(explicit)
        .map_err(|_| (3, "Cannot open the selected project directory.".into()))?;
    let mut scan = Scan {
        root: &root,
        cli,
        probes: Probes::new(&root, cli.no_exec, cli.timeout),
        local,
        docker: Docker::default(),
    };
    let mut s = scan.scope(&root, config::load(&root, cli.config.as_deref())?);
    let mut members = Vec::new();
    if cli.recursive {
        let (paths, limited) = discovery::members(&root, cli.max_depth, cli.max_projects);
        if limited {
            s.push(
                "ED063",
                "project",
                "Discovery",
                Unknown,
                "Directory unreadable or traversal limit reached.",
                ".",
            );
        }
        for path in paths {
            members.push(scan.scope(&path, config::load(&path, None)?))
        }
    }
    if s.project.stacks.is_empty() && members.is_empty() {
        s.push(
            "ED053",
            "project",
            "Discovery",
            Unknown,
            "No supported project detected.",
            ".",
        )
        .suggestion = Some("Run envora check with an explicit project directory or --recursive.");
    }
    Ok(Report::new(s, members))
}
