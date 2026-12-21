use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Pass,
    Warn,
    Fail,
    Skip,
    Unknown,
    Info,
}

pub fn clean(value: &str) -> String {
    if value.contains("://")
        || value.contains("-----BEGIN ")
        || value.to_ascii_lowercase().contains("authorization:")
    {
        return "[redacted]".into();
    }
    value
        .chars()
        .take(512)
        .map(|c| match c {
            '\u{ad}'
            | '\u{61c}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}' => '?',
            _ if c.is_control() => '?',
            _ => c,
        })
        .collect()
}

pub const CATALOG: &[(&str, &str, &str)] = &[
    (
        "ED000",
        "Tool available",
        "The selected executable or its package metadata supplied a usable version, or a requested probe was disabled.",
    ),
    (
        "ED001",
        "Missing tool",
        "No matching executable was found on PATH. Install the tool or activate the correct toolchain and check PATH.",
    ),
    (
        "ED002",
        "Version mismatch",
        "The selected version does not meet the declaration. Required features or APIs may be unavailable. Compare the reported source with the active version manager before switching versions.",
    ),
    (
        "ED003",
        "Conflicting requirements",
        "Version declarations disagree. Reconcile the listed sources before choosing a runtime.",
    ),
    (
        "ED004",
        "Project evidence",
        "A project marker or declaration was found. Static evidence alone cannot establish installation or compatibility.",
    ),
    (
        "ED010",
        "Missing package manager",
        "The project names a package manager that could not be found. Check its installation and PATH.",
    ),
    (
        "ED011",
        "Manager conflict",
        "Different lockfiles or declarations point to different managers. Confirm the intended workflow with the project maintainers.",
    ),
    (
        "ED012",
        "Dependency indicators",
        "Installation markers are only hints. Workspaces, custom locations and alternative installers can change the layout.",
    ),
    (
        "ED013",
        "Virtual environment",
        "A virtual environment isolates Python dependencies. Its presence does not verify installed packages or the active interpreter.",
    ),
    (
        "ED020",
        "Environment file",
        "Templates suggest expected configuration. The shell can supply variables even if a local file is absent.",
    ),
    (
        "ED021",
        "Missing variable",
        "A named variable was not found. Check the template and shell, then obtain any required settings through a trusted channel.",
    ),
    (
        "ED022",
        "Empty variable",
        "An assignment exists but has no value. Check whether the application allows empty strings.",
    ),
    (
        "ED023",
        "Duplicate assignment",
        "A key occurs more than once in the same file. Remove ambiguity before relying on loader precedence.",
    ),
    (
        "ED024",
        "Variable present",
        "A named setting is available. Contents are neither validated nor reported.",
    ),
    (
        "ED025",
        "Unclear dotenv syntax",
        "Malformed or unsupported input prevents reliable interpretation. Check quotes, key names and assignment syntax.",
    ),
    (
        "ED030",
        "Docker CLI missing",
        "Docker use may be optional. Check the project workflow and Docker installation.",
    ),
    (
        "ED031",
        "Docker daemon",
        "Only the conventional local Unix socket is probed. Check Docker Desktop, socket permissions and the chosen context.",
    ),
    (
        "ED032",
        "Compose plugin",
        "Check the Docker Compose v2 plugin installation. Custom paths may be undetected.",
    ),
    (
        "ED033",
        "Compose metadata",
        "Static analysis covers a subset of Compose. Review profiles, substitutions and published ports.",
    ),
    (
        "ED034",
        "Compose file reference",
        "A referenced local file or context is missing or could not be verified safely.",
    ),
    (
        "ED040",
        "Port occupied",
        "A loopback listener may be an existing development server. Confirm ownership before selecting a different port.",
    ),
    (
        "ED041",
        "Service unreachable",
        "A local TCP connection was refused. Check service startup and published host ports.",
    ),
    (
        "ED042",
        "Local TCP observation",
        "A TCP handshake does not verify identity, authentication or health. Non-loopback interfaces are outside this check.",
    ),
    (
        "ED050",
        "Invalid project metadata",
        "A project file could not be parsed as expected. Check its syntax and field types.",
    ),
    (
        "ED051",
        "Unsupported requirement",
        "A declaration cannot be compared safely offline. Check aliases, syntax and version manager configuration.",
    ),
    (
        "ED052",
        "Input unavailable",
        "A file could not be read safely. Check its type, size, encoding and permissions.",
    ),
    (
        "ED053",
        "No project detected",
        "No supported marker was found. Specify a project directory explicitly or add project configuration.",
    ),
    (
        "ED060",
        "Probe timed out",
        "A tool exceeded the time limit. Verify its startup behavior or increase --timeout.",
    ),
    (
        "ED061",
        "Permission denied",
        "The operating system denied access. Check local permissions without elevating Envora.",
    ),
    (
        "ED062",
        "Probe inconclusive",
        "A tool was unsafe to run, failed, or returned unexpected output. Check its origin and version manually.",
    ),
    (
        "ED063",
        "Scan limited",
        "Resource limits prevented a complete scan. Select a smaller project scope.",
    ),
];
pub fn explanation(code: &str) -> Option<(&'static str, &'static str)> {
    CATALOG.iter().find(|c| c.0 == code).map(|c| (c.1, c.2))
}

#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: &'static str,
    pub category: &'static str,
    pub name: String,
    pub status: Status,
    pub message: String,
    pub source: String,
    pub scope: String,
    pub required: Option<String>,
    pub detected: Option<String>,
    pub suggestion: Option<&'static str>,
}

#[derive(Serialize, Default)]
pub struct Project {
    #[serde(skip)]
    pub(crate) facts: Vec<crate::snapshot::Fact>,
    pub name: String,
    pub scope: String,
    pub stacks: Vec<&'static str>,
}

#[derive(Default)]
pub struct Scope {
    pub project: Project,
    pub diagnostics: Vec<Diagnostic>,
}
impl Scope {
    pub fn push(
        &mut self,
        code: &'static str,
        category: &'static str,
        name: &str,
        status: Status,
        message: &str,
        source: &str,
    ) -> &mut Diagnostic {
        self.diagnostics.push(Diagnostic {
            code,
            category,
            name: clean(name),
            status,
            message: clean(message),
            source: clean(source),
            scope: self.project.scope.clone(),
            required: None,
            detected: None,
            suggestion: None,
        });
        self.diagnostics
            .last_mut()
            .expect("just inserted a diagnostic")
    }
    pub fn issue(&mut self, file: &str, reason: &str) {
        self.push("ED050", "project", file, Status::Warn, reason, file);
    }
    pub fn stack(&mut self, name: &'static str) {
        if !self.project.stacks.contains(&name) {
            self.project.stacks.push(name);
        }
    }
}

#[derive(Serialize, Default)]
pub struct Summary {
    pub passed: usize,
    pub warnings: usize,
    pub errors: usize,
    pub unknown: usize,
    pub skipped: usize,
    pub info: usize,
}

#[derive(Serialize)]
pub struct Report {
    schema_version: u8,
    version: &'static str,
    pub project: Project,
    pub members: Vec<Project>,
    pub summary: Summary,
    pub diagnostics: Vec<Diagnostic>,
}
impl Report {
    pub fn new(root: Scope, members: Vec<Scope>) -> Self {
        let mut diagnostics = root.diagnostics;
        let mut projects = Vec::new();
        for m in members {
            projects.push(m.project);
            diagnostics.extend(m.diagnostics);
        }
        diagnostics.sort_by_key(|d| match d.category {
            "project" => 0,
            "runtime" => 1,
            "manager" => 2,
            "dependencies" => 3,
            "environment" => 4,
            "docker" => 5,
            _ => 6,
        });
        let mut seen = std::collections::BTreeSet::new();
        diagnostics.retain(|d| {
            seen.insert((
                d.scope.clone(),
                d.code,
                d.name.clone(),
                d.source.clone(),
                d.message.clone(),
            ))
        });
        let mut summary = Summary::default();
        for d in &diagnostics {
            use Status::*;
            match d.status {
                Pass => summary.passed += 1,
                Warn => summary.warnings += 1,
                Fail => summary.errors += 1,
                Unknown => summary.unknown += 1,
                Skip => summary.skipped += 1,
                Info => summary.info += 1,
            }
        }
        Self {
            schema_version: 1,
            version: env!("CARGO_PKG_VERSION"),
            project: root.project,
            members: projects,
            summary,
            diagnostics,
        }
    }
    pub fn exit(&self, strict: bool) -> u8 {
        if self.diagnostics.iter().any(|d| d.code == "ED053") {
            return 3;
        }
        let s = &self.summary;
        u8::from(s.errors > 0 || strict && s.warnings + s.unknown > 0)
    }
}
