use crate::snapshot::{Fact, Group, Policy, State};
use crate::{
    config::Expect,
    model::{Scope, Status::*},
};
use std::{
    collections::BTreeMap,
    io::ErrorKind,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpStream},
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Observation {
    Accepted,
    Refused,
    Denied,
    Unknown,
    Unchecked,
}
fn connect(ip: IpAddr, port: u16) -> Observation {
    // Windows may retry a refused loopback connection before reporting it.
    // Keep an actual timeout inconclusive on every platform.
    let deadline = if cfg!(windows) {
        Duration::from_secs(3)
    } else {
        Duration::from_millis(120)
    };
    match TcpStream::connect_timeout(&(ip, port).into(), deadline) {
        Ok(_) => Observation::Accepted,
        Err(e) => match e.kind() {
            ErrorKind::ConnectionRefused => Observation::Refused,
            ErrorKind::PermissionDenied => Observation::Denied,
            _ => Observation::Unknown,
        },
    }
}

pub fn service_type(name: &str) -> &'static str {
    match name.to_ascii_lowercase().as_str() {
        "postgres" | "postgresql" => "postgresql",
        "mariadb" => "mariadb",
        "mysql" => "mysql",
        "mongo" | "mongodb" => "mongodb",
        "redis" => "redis",
        "rabbitmq" => "rabbitmq",
        _ => "tcp",
    }
}

pub struct Local {
    disabled: bool,
    cache: BTreeMap<u16, (Option<Observation>, Option<Observation>)>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Both,
    V4,
    V6,
}
pub struct Endpoint<'a> {
    pub family: Family,
    pub service: Option<&'static str>,
    pub name: &'a str,
    pub port: u16,
    pub expect: Expect,
    pub required: bool,
    pub source: &'a str,
}
impl Local {
    pub fn new(disabled: bool) -> Self {
        Self {
            disabled,
            cache: BTreeMap::new(),
        }
    }
    pub fn check(&mut self, s: &mut Scope, e: Endpoint<'_>) {
        let port = e.port;
        let name = format!("{} {port}", e.name);
        let family = match e.family {
            Family::Both => "",
            Family::V4 => "-v4",
            Family::V6 => "-v6",
        };
        let key = format!("{}{family}:{port}", e.service.unwrap_or("tcp"));
        let policy = match e.expect {
            Expect::Observe => Policy::Observe,
            Expect::Free => Policy::Free,
            Expect::Listening if e.required => Policy::Required,
            Expect::Listening => Policy::Advisory,
        };
        let fact = |state| {
            Fact::new(
                if e.service.is_some() {
                    Group::Services
                } else {
                    Group::Ports
                },
                &key,
                state,
                policy,
            )
        };
        if self.disabled {
            s.project.facts.push(fact(State::Disabled));
            s.push(
                "ED042",
                "ports",
                &name,
                Skip,
                "Network checks disabled.",
                e.source,
            );
            return;
        }
        if self.cache.len() >= 32 && !self.cache.contains_key(&port) {
            s.project.facts.push(fact(State::Unknown));
            s.push(
                "ED063",
                "ports",
                "Loopback",
                Unknown,
                "Limit of 32 distinct ports reached.",
                ".",
            );
            return;
        }
        let cached = self.cache.entry(port).or_default();
        let v4 = if e.family == Family::V6 {
            Observation::Unchecked
        } else {
            *cached
                .0
                .get_or_insert_with(|| connect(Ipv4Addr::LOCALHOST.into(), port))
        };
        let v6 = if e.family == Family::V4 {
            Observation::Unchecked
        } else {
            *cached
                .1
                .get_or_insert_with(|| connect(Ipv6Addr::LOCALHOST.into(), port))
        };
        use Observation::{Accepted, Denied, Refused};
        let (code, status, detail) = if v4 == Accepted || v6 == Accepted {
            match e.expect {
                Expect::Free => ("ED040", Warn, "In use. A server may already be running."),
                Expect::Listening => ("ED042", Pass, "TCP reachable. Health unverified."),
                Expect::Observe => ("ED042", Info, "In use."),
            }
        } else if v4 == Denied || v6 == Denied {
            ("ED061", Unknown, "Loopback access denied.")
        } else if !matches!(v4, Refused | Observation::Unchecked)
            || !matches!(v6, Refused | Observation::Unchecked)
        {
            ("ED042", Unknown, "Loopback result inconclusive.")
        } else {
            match e.expect {
                Expect::Listening => (
                    "ED041",
                    if e.required { Fail } else { Warn },
                    "No loopback listener accepted TCP.",
                ),
                Expect::Free => (
                    "ED042",
                    Pass,
                    "No loopback listener observed. Bind availability unverified.",
                ),
                Expect::Observe => ("ED042", Info, "No loopback listener observed."),
            }
        };
        s.project.facts.push(fact(if status == Unknown {
            State::Unknown
        } else if v4 == Accepted || v6 == Accepted {
            State::Reachable
        } else {
            State::Refused
        }));
        let attribution = if e.source == "CLI" && (v4 == Accepted || v6 == Accepted) {
            format!(
                " {}",
                owner(port).unwrap_or_else(|| "Owner unknown.".into())
            )
        } else {
            String::new()
        };
        let d = s.push(
            code,
            "ports",
            &name,
            status,
            &format!("{detail} IPv4 {v4:?}, IPv6 {v6:?}.{attribution}"),
            e.source,
        );
        if code == "ED041" {
            d.suggestion = Some("Check local service startup and published host ports.")
        }
        if code == "ED040" {
            d.suggestion = Some("Check for a running instance before changing the port.")
        }
    }
}

// Linux exposes listener inodes. Limit attribution to the caller's own
// processes on explicit port queries. Never inspect argv or process environments.
#[cfg(target_os = "linux")]
fn owner(port: u16) -> Option<String> {
    use std::{
        fs,
        io::{BufRead, BufReader, Read},
        os::unix::fs::MetadataExt,
    };
    let uid = fs::metadata("/proc/self").ok()?.uid();
    let mut sockets = Vec::new();
    for file in ["/proc/net/tcp", "/proc/net/tcp6"] {
        let Ok(table) = fs::File::open(file) else {
            continue;
        };
        for row in BufReader::new(table.take(1024 * 1024))
            .lines()
            .map_while(Result::ok)
        {
            let fields: Vec<_> = row.split_whitespace().collect();
            if fields.len() < 10 || fields[3] != "0A" || fields[7].parse::<u32>().ok() != Some(uid)
            {
                continue;
            }
            let (ip, p) = fields[1].split_once(':')?;
            if u16::from_str_radix(p, 16).ok() == Some(port)
                && matches!(
                    ip,
                    "0100007F"
                        | "00000000"
                        | "00000000000000000000000000000000"
                        | "00000000000000000000000001000000"
                )
            {
                sockets.push(format!("socket:[{}]", fields[9]));
            }
        }
    }
    if sockets.len() != 1 {
        return None;
    }
    let mut budget = 20000;
    for entry in fs::read_dir("/proc").ok()?.flatten().take(4096) {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        if !entry.metadata().is_ok_and(|m| m.uid() == uid) {
            continue;
        }
        let dir = entry.path();
        let Ok(fds) = fs::read_dir(dir.join("fd")) else {
            continue;
        };
        for fd in fds.flatten() {
            if budget == 0 {
                return None;
            }
            budget -= 1;
            if fs::read_link(fd.path()).is_ok_and(|p| p.as_os_str() == sockets[0].as_str()) {
                let exe = fs::read_link(dir.join("exe")).ok()?;
                let name = exe.file_name()?.to_str()?;
                return Some(format!("Listener {name} (PID {pid})."));
            }
        }
    }
    None
}
#[cfg(not(target_os = "linux"))]
fn owner(_: u16) -> Option<String> {
    None
}
