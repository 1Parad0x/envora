use crate::snapshot::{Fact, Group, Policy, State};
use crate::{
    config::Expect,
    discovery::{COMPOSE, exists, read, regular_dir},
    environment::{ComposeEnv, key_valid},
    model::{Scope, Status, Status::*},
    network::{Endpoint, Family, Local, service_type},
    process::{Probe, Probes},
};
use serde_json::Value;
use std::{collections::BTreeMap, path::Path};

#[derive(Default)]
pub struct Docker {
    daemon: Option<(Status, &'static str)>,
}

impl Docker {
    pub fn tools(
        &mut self,
        dir: &Path,
        s: &mut Scope,
        probes: &mut Probes,
        offline: bool,
        required: bool,
    ) {
        let probe = probes.get("docker");
        s.project
            .facts
            .push(Fact::tool(Group::Docker, "docker", &probe, required));
        match &probe {
            Probe::Absent => {
                s.push(
                    "ED030",
                    "docker",
                    "Docker",
                    if required { Fail } else { Warn },
                    if required {
                        "Required Docker CLI not found on PATH."
                    } else {
                        "CLI not found on PATH. Docker may be optional."
                    },
                    "PATH",
                );
                return;
            }
            Probe::Disabled => {
                s.push(
                    "ED000",
                    "docker",
                    "Docker",
                    Skip,
                    "Execution disabled.",
                    "PATH",
                );
                return;
            }
            Probe::Version(v) => {
                s.push("ED000", "docker", "Docker", Pass, v, "PATH")
                    .detected = Some(v.clone());
            }
            _ => {
                s.push(
                    match probe {
                        Probe::Denied => "ED061",
                        Probe::Timeout => "ED060",
                        _ => "ED062",
                    },
                    "docker",
                    "Docker",
                    Unknown,
                    "CLI version unverified.",
                    "PATH",
                );
            }
        }
        let (status, msg) = *self.daemon.get_or_insert_with(|| daemon(offline));
        let status = if required && status == Warn {
            Fail
        } else {
            status
        };
        let state = match status {
            Pass => State::Reachable,
            Warn | Fail => State::Unavailable,
            Skip => State::Disabled,
            _ => State::Unknown,
        };
        s.project.facts.push(Fact::new(
            Group::Docker,
            "daemon",
            state,
            if required {
                Policy::Required
            } else {
                Policy::Advisory
            },
        ));
        let d = s.push("ED031", "docker", "Daemon", status, msg, ".");
        if matches!(status, Warn | Fail) {
            d.suggestion =
                Some("Check Docker Desktop or the local Docker service and socket permissions.")
        }
        if COMPOSE.iter().any(|f| exists(&dir.join(f))) {
            let found = [
                "/usr/lib/docker",
                "/usr/libexec/docker",
                "/usr/local/lib/docker",
                "/usr/local/libexec/docker",
            ]
            .iter()
            .any(|base| cfg!(unix) && Path::new(base).join("cli-plugins/docker-compose").is_file());
            s.push(
                "ED032",
                "docker",
                "Compose v2",
                if found { Info } else { Unknown },
                if found {
                    "Plugin file detected. Version unverified."
                } else {
                    "Plugin unconfirmed in standard system locations."
                },
                ".",
            );
        }
    }
}

#[cfg(any(unix, test))]
fn ping_succeeded(response: &[u8]) -> bool {
    let Some(offset) = response.windows(4).position(|w| w == b"\r\n\r\n") else {
        return false;
    };
    (response.starts_with(b"HTTP/1.0 200 ") || response.starts_with(b"HTTP/1.1 200 "))
        && &response[offset + 4..] == b"OK"
}

fn daemon(offline: bool) -> (Status, &'static str) {
    if offline {
        return (Skip, "Network checks disabled.");
    }
    if std::env::var_os("DOCKER_CONTEXT").is_some() || std::env::var_os("DOCKER_HOST").is_some() {
        return (
            Skip,
            "Custom or remote Docker endpoint. No connection attempted.",
        );
    }
    #[cfg(unix)]
    {
        use std::{
            io::{ErrorKind, Read, Write},
            os::unix::net::UnixStream,
            time::Duration,
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let _ = std::thread::Builder::new().spawn(move || {
            let result = (|| -> std::io::Result<bool> {
                let mut stream = UnixStream::connect("/var/run/docker.sock")?;
                stream.set_read_timeout(Some(Duration::from_millis(250)))?;
                stream.set_write_timeout(Some(Duration::from_millis(250)))?;
                stream.write_all(
                    b"GET /_ping HTTP/1.0\r\nHost: localhost\r\nConnection: close\r\n\r\n",
                )?;
                let mut buf = Vec::new();
                stream.take(4096).read_to_end(&mut buf)?;
                Ok(ping_succeeded(&buf))
            })();
            let _ = tx.send(result);
        });
        match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(Ok(true)) => (Pass, "Local Docker socket answered the ping."),
            Ok(Err(e)) if e.kind() == ErrorKind::PermissionDenied => {
                (Warn, "Permission denied on the default Docker socket.")
            }
            Ok(Err(e))
                if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) =>
            {
                (
                    Warn,
                    "Default Docker socket unavailable. Check the active context.",
                )
            }
            _ => (
                Unknown,
                "Default Docker socket did not confirm availability.",
            ),
        }
    }
    #[cfg(not(unix))]
    {
        (
            Unknown,
            "Local Docker transport not supported on this platform.",
        )
    }
}

fn port_number(text: &str, env: &ComposeEnv) -> Option<u16> {
    let number = if let Some(spec) = text.strip_prefix("${").and_then(|v| v.strip_suffix('}')) {
        let (key, default) = spec.split_once(":-").or_else(|| spec.split_once('-'))?;
        if !key_valid(key)
            || env.uncertain
            || env
                .state(key)
                .is_some_and(|empty| !empty || !spec.contains(":-"))
        {
            return None;
        }
        default
    } else {
        text
    };
    number.parse().ok().filter(|n| *n != 0)
}
fn published(v: &Value, env: &ComposeEnv) -> Option<(u16, Family)> {
    if v.is_object() {
        if v.get("protocol").is_some_and(|p| p != "tcp")
            || v.get("host_ip")
                .is_some_and(|ip| ip != "0.0.0.0" && ip != "::" && ip != "127.0.0.1" && ip != "::1")
        {
            return None;
        }
        let target = v.get("target")?;
        target
            .as_str()
            .unwrap_or(&target.to_string())
            .parse::<std::num::NonZeroU16>()
            .ok()?;
        let p = v.get("published")?;
        let family = match v["host_ip"].as_str() {
            Some("::" | "::1") => Family::V6,
            Some(_) => Family::V4,
            None => Family::Both,
        };
        return Some((
            port_number(p.as_str().unwrap_or(&p.to_string()), env)?,
            family,
        ));
    }
    let raw = v.as_str()?;
    let raw = raw.strip_suffix("/tcp").unwrap_or(raw);
    let (host, target) = raw.rsplit_once(':')?;
    target.parse::<std::num::NonZeroU16>().ok()?;
    let (number, family) = if let Some(h) = host
        .strip_prefix("127.0.0.1:")
        .or_else(|| host.strip_prefix("0.0.0.0:"))
    {
        (h, Family::V4)
    } else if let Some(h) = host
        .strip_prefix("[::1]:")
        .or_else(|| host.strip_prefix("[::]:"))
    {
        (h, Family::V6)
    } else {
        (host, Family::Both)
    };
    Some((port_number(number, env)?, family))
}

fn variables(value: &Value, keys: &mut BTreeMap<String, u8>) {
    match value {
        Value::Array(values) => {
            for v in values {
                variables(v, keys)
            }
        }
        Value::Object(o) => {
            for v in o.values() {
                variables(v, keys)
            }
        }
        Value::String(v) => {
            let mut raw = v.as_str();
            while let Some((_, tail)) = raw.split_once('$') {
                if let Some(after) = tail.strip_prefix('$') {
                    raw = after;
                    continue;
                }
                raw = tail;
                if let Some((expr, after)) = tail.strip_prefix('{').and_then(|s| s.split_once('}'))
                {
                    raw = after;
                    let end = expr.find([':', '?', '-', '+']).unwrap_or(expr.len());
                    let (key, op) = expr.split_at(end);
                    if !key_valid(key) || keys.len() >= 256 {
                        continue;
                    }
                    let force = if op.starts_with(":?") {
                        2
                    } else if op.starts_with('?') {
                        1
                    } else if op.is_empty() {
                        0
                    } else {
                        continue;
                    };
                    let entry = keys.entry(key.into()).or_default();
                    *entry = (*entry).max(force);
                }
            }
        }
        _ => {}
    }
}

fn reference(dir: &Path, s: &mut Scope, f: &str, item: &Value, build: bool) {
    let name = item
        .as_str()
        .or_else(|| item[if build { "context" } else { "path" }].as_str())
        .unwrap_or("");
    let path = name.strip_prefix("./").unwrap_or(name);
    let kind = if build { "Build context" } else { "env_file" };
    if build && name == "." {
        return;
    }
    if path.is_empty()
        || path == ".."
        || path.len() > 128
        || !path
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    {
        s.push(
            "ED034",
            "docker",
            kind,
            Unknown,
            "Dynamic or non-local reference left unchecked.",
            f,
        );
        return;
    }
    let candidate = dir.join(path);
    let found = if build {
        regular_dir(&candidate)
    } else {
        candidate
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && !crate::discovery::linked(&m))
    };
    if !found {
        s.push(
            "ED034",
            "docker",
            kind,
            if item["required"] == false {
                Info
            } else {
                Warn
            },
            "Local reference missing or unsafe.",
            f,
        );
    }
}

pub struct Compose<'a> {
    pub env: &'a ComposeEnv,
    pub local: &'a mut Local,
    pub docker: bool,
    pub ports: bool,
    pub environment: bool,
}

impl Compose<'_> {
    pub fn inspect(&mut self, dir: &Path, s: &mut Scope) {
        for &f in COMPOSE {
            let Some(data) = read(dir, f, s) else {
                continue;
            };
            let options = serde_saphyr::options! {budget:serde_saphyr::budget!{
                max_depth:48,max_events:30000,max_nodes:15000,max_aliases:50,max_total_scalar_bytes:1048576,
            }};
            let Ok(doc) = serde_saphyr::from_str_with_options::<Value>(&data, options) else {
                s.issue(f, "Invalid or unsupported Compose YAML.");
                continue;
            };
            let Some(services) = doc["services"].as_object() else {
                s.issue(f, "Expected a services mapping.");
                continue;
            };
            if services.len() > 64 {
                s.push(
                    "ED063",
                    "docker",
                    "Services",
                    Unknown,
                    "Only the first 64 services inspected.",
                    f,
                );
            }
            let mut keys = BTreeMap::new();
            for (name, service) in services.iter().take(64) {
                if !service.is_object() {
                    s.issue(f, "Invalid service definition.");
                    continue;
                }
                let profile = service.get("profiles").is_some();
                let image = service["image"]
                    .as_str()
                    .unwrap_or("")
                    .rsplit('/')
                    .next()
                    .unwrap_or("")
                    .split([':', '@'])
                    .next()
                    .unwrap_or("");
                let db = matches!(
                    image,
                    "postgres" | "mysql" | "mariadb" | "redis" | "mongo" | "rabbitmq"
                );
                if self.docker {
                    let desc = if profile {
                        "Profile-dependent service. Probes skipped."
                    } else if db {
                        "Database or broker image declared."
                    } else {
                        "Service declared."
                    };
                    s.push("ED033", "docker", name, Info, desc, f);
                    if !profile {
                        if let Some(item) = service.get("env_file") {
                            if let Some(files) = item.as_array() {
                                for file in files.iter().take(16) {
                                    reference(dir, s, f, file, false)
                                }
                            } else {
                                reference(dir, s, f, item, false)
                            }
                        }
                        if let Some(item) = service.get("build") {
                            reference(dir, s, f, item, true)
                        }
                    }
                }
                if profile {
                    continue;
                }
                if self.environment {
                    variables(service, &mut keys)
                }
                if self.ports
                    && let Some(entries) = service.get("ports")
                {
                    let Some(entries) = entries.as_array() else {
                        s.issue(f, "Expected a list of published ports.");
                        continue;
                    };
                    for item in entries.iter().take(32) {
                        if let Some((port, family)) = published(item, self.env) {
                            self.local.check(
                                s,
                                Endpoint {
                                    family,
                                    service: db.then(|| service_type(image)),
                                    name,
                                    port,
                                    expect: if db {
                                        Expect::Listening
                                    } else {
                                        Expect::Observe
                                    },
                                    required: false,
                                    source: f,
                                },
                            );
                        } else {
                            s.push(
                                "ED033",
                                "ports",
                                name,
                                Skip,
                                "No supported static host TCP mapping.",
                                f,
                            );
                        }
                    }
                }
            }
            for (key, force) in keys {
                let state = self.env.state(&key);
                let observed = if self.env.uncertain && std::env::var_os(&key).is_none() {
                    State::Unknown
                } else {
                    match state {
                        None => State::Missing,
                        Some(true) => State::Empty,
                        Some(false) => State::Present,
                    }
                };
                let policy = match force {
                    2 => Policy::Required,
                    1 => Policy::Set,
                    _ => Policy::Advisory,
                };
                s.project.facts.push(Fact::new(
                    Group::Environment,
                    &format!("compose.{key}"),
                    observed,
                    policy,
                ));
                let missing = state.is_none() || (force == 2 && state == Some(true));
                let status = if !missing {
                    Pass
                } else if self.env.uncertain {
                    Unknown
                } else if force > 0 {
                    Fail
                } else {
                    Warn
                };
                let (code, msg) = if !missing {
                    ("ED024", "Compose substitution available.")
                } else if state.is_some() {
                    ("ED022", "Compose requires a nonempty value.")
                } else {
                    ("ED021", "Compose substitution is missing.")
                };
                let d = s.push(code, "environment", &key, status, msg, f);
                if missing {
                    d.suggestion =
                        Some("Review Compose substitutions and supply settings securely.")
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn docker_ping_requires_a_success_status_and_exact_body() {
        assert!(ping_succeeded(b"HTTP/1.0 200 OK\r\n\r\nOK"));
        assert!(ping_succeeded(
            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nOK"
        ));
        assert!(!ping_succeeded(b"HTTP/1.1 200 OK\r\n\r\nNOT OK"));
        assert!(!ping_succeeded(b"HTTP/1.1 500 Error\r\n\r\nOK"));
    }
    #[test]
    fn installed_cli_with_inaccessible_daemon() {
        let dir = tempfile::tempdir().unwrap();
        let mut probes = Probes::new(dir.path(), false, 1);
        probes.seed("docker", Probe::Version("27.0.0".into()));
        let mut docker = Docker {
            daemon: Some((Warn, "Permission denied on the default Docker socket.")),
        };
        let mut s = Scope::default();
        docker.tools(dir.path(), &mut s, &mut probes, false, false);
        assert_eq!(s.diagnostics[0].status, Pass);
        assert_eq!(s.diagnostics[1].code, "ED031");
        assert_eq!(s.diagnostics[1].status, Warn);
        assert!(s.diagnostics[1].suggestion.is_some());
    }
}
