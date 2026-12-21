use clap::{CommandFactory, Parser};
use envora::{
    cli::{Action, Category, Cli, Format},
    diff, engine,
    model::explanation,
    output,
    snapshot::Snapshot,
};
use std::{
    fs::OpenOptions,
    io::{self, Write},
    process::ExitCode,
};

fn run(c: &Cli) -> Result<u8, (u8, String)> {
    if (c.json && c.format.is_some())
        || (c.verbose && c.quiet)
        || (!c.only.is_empty() && !c.skip.is_empty())
    {
        return Err((2, "Conflicting options. Check --help.".into()));
    }
    if matches!(
        c.command,
        Some(
            Action::Init { .. }
                | Action::Explain { .. }
                | Action::Version
                | Action::Completions { .. }
        )
    ) && (c.json || c.format.is_some() || c.output.is_some())
    {
        return Err((2, "Report options require a diagnostic command.".into()));
    }
    for category in c.only.iter().chain(&c.skip) {
        let diff = matches!(c.command, Some(Action::Diff { .. }));
        if diff && matches!(category, Category::Node | Category::Python | Category::Rust) {
            return Err((
                2,
                "Use --only runtimes, managers or dependencies for diff.".into(),
            ));
        }
        if !diff
            && matches!(
                category,
                Category::Runtimes
                    | Category::Managers
                    | Category::Services
                    | Category::Dependencies
                    | Category::Platform
            )
        {
            return Err((
                2,
                "This category is for diff. Use an ecosystem such as --only node.".into(),
            ));
        }
    }
    let path = match &c.command {
        Some(Action::Snapshot { path, private }) => {
            if c.strict {
                return Err((
                    2,
                    "Use --strict with check or diff. Snapshots can include failed checks.".into(),
                ));
            }
            if matches!(c.format, Some(Format::Terminal | Format::Markdown))
                || *private && c.recursive
            {
                return Err((
                    2,
                    "Snapshots are JSON. Private snapshots cover the root only.".into(),
                ));
            }
            let mut scan = c.clone();
            if *private {
                scan.no_network = true;
            }
            let report = engine::scan(&scan, path.as_deref())?;
            let result = Snapshot::collect(report, *private, c.recursive)?.encode()?;
            return emit(c, &result, 0);
        }
        Some(Action::Diff {
            baseline,
            target,
            project,
        }) => {
            let first = Snapshot::read(baseline)?;
            let second = if let Some(file) = target {
                if c.config.is_some() || c.recursive {
                    return Err((
                        2,
                        "Two-file comparison does not use project configuration or traversal."
                            .into(),
                    ));
                }
                Snapshot::read(file)?
            } else {
                let mut live = c.clone();
                live.recursive |= first.recursive;
                if first.private {
                    live.no_network = true;
                    live.recursive = false
                }
                let report = engine::scan(&live, project.as_deref())?;
                Snapshot::collect(report, first.private, live.recursive)?
            };
            let comparison = diff::compare(&first, &second, c, target.is_none());
            return emit(
                c,
                &output::comparison(&comparison, c)?,
                comparison.exit(c.strict),
            );
        }
        Some(Action::Explain { code }) => {
            let Some((name, why)) = explanation(code) else {
                return Err((2, "Unknown diagnostic code. Try ED002.".into()));
            };
            writeln!(io::stdout(), "{code} - {name}\n\n{why}").map_err(write_error)?;
            return Ok(0);
        }
        Some(Action::Version) => {
            writeln!(io::stdout(), "envora {}", env!("CARGO_PKG_VERSION")).map_err(write_error)?;
            return Ok(0);
        }
        Some(Action::Completions { shell }) => {
            let mut buf = Vec::new();
            clap_complete::generate(*shell, &mut Cli::command(), "envora", &mut buf);
            io::stdout().write_all(&buf).map_err(write_error)?;
            return Ok(0);
        }
        Some(Action::Init { dry_run }) => {
            let text = envora::config::template();
            if *dry_run {
                io::stdout()
                    .write_all(text.as_bytes())
                    .map_err(write_error)?;
            } else {
                OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(envora::config::FILE)
                    .map_err(|_| {
                        (
                            3,
                            "Cannot create .envora.toml. Check for an existing file or link."
                                .into(),
                        )
                    })?
                    .write_all(text.as_bytes())
                    .map_err(write_error)?;
                writeln!(io::stdout(), "Created .envora.toml").map_err(write_error)?;
            }
            return Ok(0);
        }
        Some(Action::Port { .. }) => None,
        Some(
            Action::Check { path }
            | Action::Ports { path }
            | Action::Env { path }
            | Action::Detect { path },
        ) => path.as_deref(),
        None => None,
    };
    let report = engine::scan(c, path)?;
    let result = output::render(&report, c)?;
    emit(c, &result, report.exit(c.strict))
}

fn emit(c: &Cli, result: &str, code: u8) -> Result<u8, (u8, String)> {
    if let Some(path) = &c.output {
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options
            .open(path)
            .map_err(|_| {
                (
                    3,
                    "Cannot create report. Choose a new writable path.".into(),
                )
            })?
            .write_all(result.as_bytes())
            .map_err(write_error)?;
    } else {
        io::stdout()
            .write_all(result.as_bytes())
            .map_err(write_error)?;
    }
    Ok(code)
}
fn write_error(_: io::Error) -> (u8, String) {
    (3, "Unable to write output.".into())
}

fn json_error(code: u8, message: &str) {
    let error = serde_json::json!({
        "schema_version": 1,
        "exit_code": code,
        "error": message
    });
    let _ = writeln!(io::stdout(), "{error}");
}

fn main() -> ExitCode {
    let cli = Cli::try_parse().unwrap_or_else(|error| {
        let args = std::env::args_os().collect::<Vec<_>>();
        let json = args.iter().any(|a| a == "--json" || a == "--format=json")
            || args
                .windows(2)
                .any(|p| p[0] == "--format" && p[1] == "json");
        if error.use_stderr() && json {
            json_error(2, "Invalid arguments. See envora --help.");
            std::process::exit(2)
        }
        error.exit()
    });
    match run(&cli) {
        Ok(code) => code.into(),
        Err((code, error)) => {
            if cli.json
                || matches!(cli.format, Some(Format::Json))
                || matches!(cli.command, Some(Action::Snapshot { .. }))
            {
                json_error(code, &error);
            } else {
                let _ = writeln!(io::stderr(), "envora: {error}");
            }
            code.into()
        }
    }
}
