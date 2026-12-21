use clap::{Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

#[derive(Clone, Parser)]
#[command(
    version,
    about = "Works on my machine? Find out why.",
    after_help = "Scan categories: node, python, rust, environment, docker, ports.\nExamples:\n  envora\n  envora check ./app --only node\n  envora --json --strict\n  envora snapshot --output working.json\n  envora diff working.json\n  envora explain ED002"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Action>,
    /// Use a specific TOML configuration for the root
    #[arg(long, global = true)]
    pub config: Option<PathBuf>,
    /// Inspect nested project scopes
    #[arg(long, global = true)]
    pub recursive: bool,
    #[arg(long,global=true,default_value_t=5,value_parser=clap::value_parser!(u8).range(1..=12))]
    pub max_depth: u8,
    #[arg(long,global=true,default_value_t=64,value_parser=clap::value_parser!(u16).range(1..=128))]
    pub max_projects: u16,
    /// Emit schema v1 JSON
    #[arg(long, global = true, conflicts_with = "format")]
    pub json: bool,
    #[arg(long, global = true, value_enum)]
    pub format: Option<Format>,
    /// Write to a new file instead of stdout
    #[arg(long, global = true)]
    pub output: Option<PathBuf>,
    /// Include explanations
    #[arg(short, long, global = true, conflicts_with = "quiet")]
    pub verbose: bool,
    /// Only show problems and summary in terminal output
    #[arg(short, long, global = true)]
    pub quiet: bool,
    /// Fail on warnings and unknowns, or any diff entry
    #[arg(long, global = true)]
    pub strict: bool,
    /// Disable ANSI colors
    #[arg(long, global = true)]
    pub no_color: bool,
    /// Use plain ASCII status labels
    #[arg(long, global = true)]
    pub ascii: bool,
    /// Disable local socket checks
    #[arg(long, global = true)]
    pub no_network: bool,
    /// Never start child processes
    #[arg(long, global = true)]
    pub no_exec: bool,
    /// Maximum seconds per executable probe
    #[arg(long,global=true,default_value_t=2,value_parser=clap::value_parser!(u64).range(1..=15))]
    pub timeout: u64,
    /// Select ecosystems for scans or comparison groups for diff
    #[arg(
        long,
        global = true,
        value_enum,
        hide_possible_values = true,
        value_delimiter = ',',
        conflicts_with = "skip"
    )]
    pub only: Vec<Category>,
    /// Exclude categories from a scan or comparison
    #[arg(
        long,
        global = true,
        value_enum,
        hide_possible_values = true,
        value_delimiter = ','
    )]
    pub skip: Vec<Category>,
}

#[derive(Clone, Subcommand)]
pub enum Action {
    /// Diagnose the current or specified project
    #[command(
        after_help = "Examples:\n  envora check . --no-exec --no-network\n  envora check ./api --strict --format json"
    )]
    Check { path: Option<PathBuf> },
    /// Capture shareable JSON for review, even when requirements fail
    #[command(
        after_help = "Examples:\n  envora snapshot --output working.json\n  envora snapshot ./app --private --no-network"
    )]
    Snapshot {
        path: Option<PathBuf>,
        /// Only root tool and dependency facts. Omit platform, variables and endpoints
        #[arg(long)]
        private: bool,
    },
    /// Compare a baseline with this machine or a second saved snapshot
    #[command(
        after_help = "The first file is the baseline. Two files are compared offline.\nGroups: runtimes, managers, dependencies, environment, services, ports, docker, platform.\nExamples:\n  envora diff working.json --only runtimes\n  envora diff working.json broken.json --json"
    )]
    Diff {
        baseline: PathBuf,
        target: Option<PathBuf>,
        /// Explicit root for live comparison
        #[arg(long, conflicts_with = "target")]
        project: Option<PathBuf>,
    },
    /// List project markers without probing the system
    Detect { path: Option<PathBuf> },
    /// Check environment variable names and empty values
    Env { path: Option<PathBuf> },
    /// Inspect published and configured local endpoints
    Ports { path: Option<PathBuf> },
    /// Observe one loopback TCP port
    Port { port: std::num::NonZeroU16 },
    /// Create a new .envora.toml here
    Init {
        #[arg(long)]
        dry_run: bool,
    },
    /// Describe a diagnostic code
    Explain { code: String },
    /// Print the installed version
    Version,
    /// Generate shell completions
    Completions { shell: clap_complete::Shell },
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Format {
    Terminal,
    Json,
    Markdown,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, ValueEnum, Debug, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Node,
    Python,
    Rust,
    Environment,
    Docker,
    Ports,
    #[serde(skip)]
    Runtimes,
    #[serde(skip)]
    Managers,
    #[serde(skip)]
    Dependencies,
    #[serde(skip)]
    Services,
    #[serde(skip)]
    Platform,
}
impl Cli {
    pub fn enabled(&self, category: Category, config: &crate::config::Config) -> bool {
        if matches!(self.command, Some(Action::Detect { .. })) {
            return false;
        }
        if matches!(self.command, Some(Action::Env { .. })) && category != Category::Environment {
            return false;
        }
        if matches!(self.command, Some(Action::Ports { .. })) && category != Category::Ports {
            return false;
        }
        if matches!(self.command, Some(Action::Diff { .. })) {
            let selected = |group| {
                (self.only.is_empty() || self.only.contains(&group)) && !self.skip.contains(&group)
            };
            let applicable = match category {
                Category::Node | Category::Python | Category::Rust => {
                    selected(Category::Runtimes)
                        || selected(Category::Managers)
                        || selected(Category::Dependencies)
                }
                Category::Ports => selected(Category::Ports) || selected(Category::Services),
                other => selected(other),
            };
            return applicable && config.checks.get(&category).copied().unwrap_or(true);
        }
        if !self.only.is_empty() {
            return self.only.contains(&category);
        }
        !self.skip.contains(&category) && config.checks.get(&category).copied().unwrap_or(true)
    }
}
