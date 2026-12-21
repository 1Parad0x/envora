use crate::model::{Scope, Status};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

pub const NODE: &[&str] = &[
    "package.json",
    "package-lock.json",
    "npm-shrinkwrap.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "bun.lock",
    "bun.lockb",
    ".nvmrc",
    ".node-version",
    "pnpm-workspace.yaml",
];
pub const PYTHON: &[&str] = &[
    "pyproject.toml",
    "requirements.txt",
    "Pipfile",
    "Pipfile.lock",
    "poetry.lock",
    "uv.lock",
    ".python-version",
    "setup.cfg",
    "setup.py",
];
pub const RUST: &[&str] = &[
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain",
    "rust-toolchain.toml",
];
pub const TEMPLATES: &[&str] = &[".env.example", ".env.sample", ".env.template", ".env.dist"];
pub const VALUES: &[&str] = &[".env", ".env.local", ".env.development"];
pub const COMPOSE: &[&str] = &[
    "compose.yaml",
    "compose.yml",
    "docker-compose.yaml",
    "docker-compose.yml",
];
pub const GROUPS: &[(&str, &[&str])] = &[
    ("node", NODE),
    ("docker", COMPOSE),
    ("docker", &["Dockerfile", ".dockerignore"]),
    ("config", &[crate::config::FILE]),
    ("go", &["go.mod", "go.sum", "go.work"]),
    (
        "java",
        &[
            "pom.xml",
            "build.gradle",
            "build.gradle.kts",
            "gradlew",
            "mvnw",
        ],
    ),
    ("php", &["composer.json", "composer.lock"]),
    ("ruby", &["Gemfile", "Gemfile.lock", ".ruby-version"]),
    ("python", PYTHON),
    ("rust", RUST),
    ("environment", TEMPLATES),
    ("environment", VALUES),
    ("versions", &[".tool-versions", ".mise.toml", "mise.toml"]),
];

pub fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}
pub fn regular_dir(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|m| m.is_dir() && !linked(&m))
}
pub fn linked(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        m.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        m.is_symlink()
    }
}

pub fn has_marker(path: &Path) -> bool {
    GROUPS
        .iter()
        .any(|(_, names)| names.iter().any(|n| exists(&path.join(n))))
}
pub fn root(explicit: Option<&Path>) -> io::Result<PathBuf> {
    let here = explicit.unwrap_or(Path::new(".")).canonicalize()?;
    if !here.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    if explicit.is_none() {
        for dir in here.ancestors().take(16) {
            if dir == here && has_marker(dir)
                || GROUPS.iter().any(|(stack, files)| {
                    *stack != "environment"
                        && *stack != "versions"
                        && files.iter().any(|f| exists(&dir.join(f)))
                })
            {
                return Ok(dir.to_owned());
            }
            if exists(&dir.join(".git")) {
                break;
            }
        }
    }
    Ok(here)
}

pub const MAX_BYTES: u64 = 512 * 1024;
pub fn bounded(path: &Path) -> io::Result<String> {
    bounded_to(path, MAX_BYTES)
}
pub fn bounded_to(path: &Path, limit: u64) -> io::Result<String> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || linked(&meta) || meta.len() > limit {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut buf = String::new();
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    file.take(limit + 1).read_to_string(&mut buf)?;
    if buf.len() as u64 > limit {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(buf)
}

pub fn read(dir: &Path, file: &str, s: &mut Scope) -> Option<String> {
    match bounded(&dir.join(file)) {
        Ok(v) => Some(v),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => {
            let code = if e.kind() == io::ErrorKind::PermissionDenied {
                "ED061"
            } else {
                "ED052"
            };
            s.push(
                code,
                "project",
                file,
                Status::Unknown,
                "Cannot read safely. Check permissions, file type, UTF-8 and 512 KiB limit.",
                file,
            );
            None
        }
    }
}

const IGNORE: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    "vendor",
    ".venv",
    "venv",
    "__pycache__",
    ".next",
    ".nuxt",
    ".cache",
    "coverage",
    ".pnpm",
    ".yarn",
];

pub fn members(root: &Path, depth: u8, limit: u16) -> (Vec<PathBuf>, bool) {
    let mut dirs = vec![(root.to_owned(), 0)];
    let mut projects = Vec::new();
    let mut remaining = 10000;
    let mut limited = false;
    while let Some((dir, d)) = dirs.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            limited = true;
            continue;
        };
        let mut children = Vec::new();
        for entry in entries {
            if remaining == 0 {
                return (projects, true);
            }
            remaining -= 1;
            let Ok(entry) = entry else {
                limited = true;
                continue;
            };
            let path = entry.path();
            if !regular_dir(&path)
                || IGNORE.contains(&entry.file_name().to_string_lossy().as_ref())
                || exists(&path.join(".git"))
            {
                continue;
            }
            children.push(path);
        }
        children.sort();
        for path in &children {
            if has_marker(path) {
                if projects.len() >= usize::from(limit) {
                    return (projects, true);
                }
                projects.push(path.clone());
            }
        }
        if d + 1 < depth {
            dirs.extend(children.into_iter().rev().map(|p| (p, d + 1)))
        }
    }
    (projects, limited)
}
