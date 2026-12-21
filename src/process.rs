//! Only fixed native tool probes. PATH is user-controlled, but entries inside the
//! checkout, relative paths, store launchers and script shims are never executed.
use crate::discovery::{bounded, exists};
use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq)]
pub enum Probe {
    Version(String),
    Present,
    Absent,
    Disabled,
    Unsafe,
    Timeout,
    Denied,
}

pub struct Probes {
    protected: Vec<PathBuf>,
    timeout: Duration,
    disabled: bool,
    cache: BTreeMap<&'static str, Probe>,
}
impl Probes {
    pub fn new(root: &Path, disabled: bool, timeout: u64) -> Self {
        let mut protected = vec![boundary(root)];
        if let Ok(cwd) = env::current_dir()
            && cwd != root
            && cwd.parent().is_some()
            && (cwd.ancestors().any(|a| exists(&a.join(".git")))
                || crate::discovery::has_marker(&cwd))
        {
            protected.push(boundary(&cwd));
        }
        Self {
            protected,
            disabled,
            timeout: Duration::from_secs(timeout),
            cache: BTreeMap::new(),
        }
    }
    #[cfg(test)]
    pub(crate) fn seed(&mut self, tool: &'static str, probe: Probe) {
        self.cache.insert(tool, probe);
    }
    pub fn get(&mut self, tool: &'static str) -> Probe {
        if self.disabled {
            return Probe::Disabled;
        }
        if let Some(p) = self.cache.get(tool) {
            return p.clone();
        }
        let mut p = self.find(tool);
        if tool == "python3" && matches!(p, Probe::Absent | Probe::Unsafe) {
            let alternative = self.find("python");
            if alternative != Probe::Absent {
                p = alternative
            }
        }
        self.cache.insert(tool, p.clone());
        p
    }
    pub fn outside(&self, path: &Path) -> bool {
        !self.protected.iter().any(|r| path.starts_with(r))
    }
    fn find(&self, tool: &str) -> Probe {
        let Some(path) = env::var_os("PATH") else {
            return Probe::Absent;
        };
        if path.is_empty() {
            return Probe::Absent;
        }
        let mut fallback = Probe::Absent;
        for (i, dir) in env::split_paths(&path).enumerate() {
            if i >= 256 {
                return Probe::Unsafe;
            }
            #[cfg(windows)]
            if dir.to_string_lossy().starts_with(r"\\") {
                fallback = Probe::Unsafe;
                continue;
            }
            if !dir.is_absolute()
                || !self.outside(&dir)
                || dir.components().any(|c| {
                    matches!(
                        c.as_os_str().to_str(),
                        Some(
                            "WindowsApps" | "node_modules" | ".venv" | "venv" | "target" | "shims"
                        )
                    )
                })
            {
                if !dir.is_absolute()
                    || dir
                        .join(format!("{tool}{}", env::consts::EXE_SUFFIX))
                        .is_file()
                {
                    fallback = Probe::Unsafe;
                }
                continue;
            }
            let candidate = dir.join(format!("{tool}{}", env::consts::EXE_SUFFIX));
            #[cfg(windows)]
            if matches!(
                tool,
                "npm" | "pnpm" | "yarn" | "bun" | "poetry" | "uv" | "pipenv"
            ) && candidate.with_extension("cmd").is_file()
            {
                fallback = Probe::Present
            }
            let real = match candidate.canonicalize() {
                Ok(p) => p,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) if e.kind() == io::ErrorKind::PermissionDenied => return Probe::Denied,
                _ => return Probe::Unsafe,
            };
            if !self.outside(&real)
                || !real.is_file()
                || real.components().any(|c| {
                    matches!(
                        c.as_os_str().to_str(),
                        Some("WindowsApps" | ".venv" | "venv" | "shims" | "target")
                    )
                })
            {
                fallback = Probe::Unsafe;
                continue;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if !real
                    .metadata()
                    .is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
                {
                    fallback = Probe::Denied;
                    continue;
                }
            }
            // Avoid invoking Corepack, npm hooks or package-manager wrappers.
            if matches!(
                tool,
                "npm" | "pnpm" | "yarn" | "bun" | "poetry" | "uv" | "pipenv"
            ) {
                if let Some(parent) = real.parent().and_then(Path::parent)
                    && let Ok(meta) = bounded(&parent.join("package.json"))
                    && let Ok(v) = serde_json::from_str::<serde_json::Value>(&meta)
                    && v["name"] == tool
                    && let Some(ver) = v["version"].as_str()
                    && let Some(ver) = plain_version(ver)
                {
                    return Probe::Version(ver);
                }
                return Probe::Present;
            }
            // Do not dispatch the version flag to an unrelated symlink target.
            let stem = real
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .trim_end_matches(".exe");
            if stem != tool
                && !(matches!(tool, "rustc" | "cargo") && stem == "rustup")
                && !(tool.starts_with("python")
                    && stem
                        .strip_prefix("python")
                        .is_some_and(|v| v.bytes().all(|b| b.is_ascii_digit() || b == b'.')))
            {
                return Probe::Unsafe;
            }
            return self.native(&real, tool);
        }
        fallback
    }
    fn native(&self, real: &Path, tool: &str) -> Probe {
        if real.components().any(|c| c.as_os_str() == "node_modules") {
            return Probe::Unsafe;
        }
        let mut header = [0; 4];
        if fs::File::open(real)
            .and_then(|mut f| f.read_exact(&mut header))
            .is_err()
            || !matches!(
                &header,
                b"\x7fELF" | b"\xcf\xfa\xed\xfe" | b"\xca\xfe\xba\xbe" | b"\xca\xfe\xba\xbf"
            ) && !header.starts_with(b"MZ")
        {
            return Probe::Unsafe;
        }
        let mut cmd = Command::new(real);
        cmd.env_clear()
            .current_dir(real.ancestors().last().unwrap_or(real));
        #[cfg(windows)]
        if let Some(system) = env::var_os("SystemRoot") {
            cmd.env("SystemRoot", system);
        }
        if matches!(tool, "rustc" | "cargo" | "rustup") {
            let home = env::var_os("RUSTUP_HOME")
                .map(PathBuf::from)
                .or_else(|| env::home_dir().map(|d| d.join(".rustup")));
            if let Some(home) = home
                && home.is_absolute()
                && let Ok(home) = home.canonicalize()
                && self.outside(&home)
            {
                cmd.env("RUSTUP_HOME", home);
            }
            cmd.env("RUSTUP_AUTO_INSTALL", "0")
                .env("RUSTUP_NO_UPDATE_CHECK", "1");
            if real.file_stem().is_some_and(|s| s == "rustup") && tool != "rustup" {
                // Dispatch rustup by proxy name using its configured default, never a project override.
                #[cfg(unix)]
                {
                    use std::os::unix::process::CommandExt;
                    cmd.arg0(tool);
                }
                #[cfg(not(unix))]
                {
                    return Probe::Unsafe;
                }
            }
        }
        if tool.starts_with("python") {
            cmd.args(["-I", "-S"]);
        }
        cmd.arg("--version");
        capture(cmd, self.timeout, tool)
    }
}

fn boundary(root: &Path) -> PathBuf {
    root.ancestors()
        .find(|p| exists(&p.join(".git")))
        .unwrap_or(root)
        .to_owned()
}

fn plain_version(value: &str) -> Option<String> {
    let v = value.trim_start_matches('v').trim_end_matches(',');
    if v.len() > 64 || !v.bytes().all(|c| c.is_ascii_digit() || c == b'.') {
        return None;
    }
    semver::Version::parse(v).ok().map(|v| v.to_string())
}

fn parse_version(tool: &str, buf: &str) -> Option<String> {
    let line = buf.trim();
    if line.chars().any(char::is_control) {
        return None;
    }
    let mut fields = line.split_ascii_whitespace();
    let first = fields.next()?;
    let value = match tool {
        "node" if fields.next().is_none() => first.strip_prefix('v')?,
        "python" | "python3" if first == "Python" => fields.next()?,
        "docker" if first == "Docker" && fields.next() == Some("version") => {
            fields.next()?.trim_end_matches(',')
        }
        "cargo" | "rustc" | "rustup" if first == tool => fields.next()?,
        _ => return None,
    };
    crate::versions::valid_version(tool, value).then(|| value.to_owned())
}

fn capture(mut cmd: Command, timeout: Duration, tool: &str) -> Probe {
    let start = Instant::now();
    let mut child = match cmd
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => return Probe::Denied,
        Err(_) => return Probe::Unsafe,
    };
    let (tx, rx) = mpsc::channel();
    let stdout = child.stdout.take();
    // Bound the read independently. Descendants retaining the pipe cannot stall us.
    let reader = thread::Builder::new().spawn(move || {
        if let Some(out) = stdout {
            let mut buf = String::new();
            if out.take(4097).read_to_string(&mut buf).is_ok() {
                let _ = tx.send(buf);
            }
        }
    });
    let outcome = loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => {
                break rx
                    .recv_timeout(timeout.saturating_sub(start.elapsed()))
                    .map_err(|e| match e {
                        mpsc::RecvTimeoutError::Timeout => Probe::Timeout,
                        _ => Probe::Unsafe,
                    });
            }
            Ok(None) if reader.is_ok() && start.elapsed() < timeout => {
                thread::sleep(Duration::from_millis(5))
            }
            other => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(if matches!(other, Ok(None)) {
                    Probe::Timeout
                } else {
                    Probe::Unsafe
                });
            }
        }
    };
    match outcome {
        Ok(buf) if buf.len() <= 4096 => parse_version(tool, &buf)
            .map(Probe::Version)
            .unwrap_or(Probe::Unsafe),
        Err(e) => e,
        _ => Probe::Unsafe,
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn probe_signatures() {
        assert_eq!(parse_version("node", "garbage 1.2.3"), None);
        assert_eq!(parse_version("node", "v20.0.0\nextra"), None);
        assert_eq!(
            parse_version("node", "v22.1.0-rc.2").as_deref(),
            Some("22.1.0-rc.2")
        );
        assert_eq!(
            parse_version("python3", "Python 3.14.0rc1").as_deref(),
            Some("3.14.0rc1")
        );
        assert_eq!(
            parse_version("docker", "Docker version 27.1.0, build 123").as_deref(),
            Some("27.1.0")
        );
    }
    #[test]
    fn timeout_kills_child() {
        let mut c = Command::new("sleep");
        c.arg("3");
        assert_eq!(
            capture(c, Duration::from_millis(40), "node"),
            Probe::Timeout
        );
    }
    #[test]
    fn rejects_unexpected_output() {
        let mut c = Command::new("echo");
        c.arg("private-token");
        assert_eq!(capture(c, Duration::from_secs(2), "node"), Probe::Unsafe);
    }
    #[test]
    fn limits_output() {
        let mut c = Command::new("echo");
        c.arg(format!("1.2.3 {}", "x".repeat(5000)));
        assert_eq!(capture(c, Duration::from_secs(2), "node"), Probe::Unsafe);
    }
}
