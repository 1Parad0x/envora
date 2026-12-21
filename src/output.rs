use crate::{
    cli::{Cli, Format},
    model::{Report, Status::*, explanation},
};
use std::{fmt::Write, io::IsTerminal};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

fn wrapped(out: &mut String, text: &str, indent: usize, width: usize) {
    let mut col = 0;
    for word in text.split_whitespace() {
        let len = word.width();
        if col > indent && col + 1 + len > width {
            out.push('\n');
            col = 0
        }
        if col == 0 {
            out.push_str(&" ".repeat(indent));
            col = indent
        } else {
            out.push(' ');
            col += 1
        }
        for c in word.chars() {
            let w = c.width().unwrap_or(0);
            if col + w > width {
                out.push('\n');
                out.push_str(&" ".repeat(indent));
                col = indent
            }
            out.push(c);
            col += w;
        }
    }
    out.push('\n');
}

fn summary(r: &Report) -> String {
    let s = &r.summary;
    [
        (s.errors, "failed"),
        (
            s.warnings,
            if s.warnings == 1 {
                "warning"
            } else {
                "warnings"
            },
        ),
        (s.passed, "passed"),
        (s.unknown, "unknown"),
        (s.skipped, "skipped"),
        (s.info, "info"),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, label)| format!("{count} {label}"))
    .collect::<Vec<_>>()
    .join(" / ")
}
fn suggestions(r: &Report) -> Vec<&str> {
    let mut items: Vec<_> = r
        .diagnostics
        .iter()
        .filter_map(|d| d.suggestion.map(|s| (d.code, s)))
        .collect();
    items.sort_by_key(|x| x.0);
    let mut unique = vec![];
    for (_, s) in items {
        if !unique.contains(&s) {
            unique.push(s)
        }
    }
    unique
}
fn paint(v: &str, style: &str, color: bool) -> String {
    if color {
        format!("\x1b[{style}m{v}\x1b[0m")
    } else {
        v.to_owned()
    }
}
fn terminal(r: &Report, c: &Cli, width: usize, color: bool) -> String {
    let paint = |v: &str, style: &str| paint(v, style, color);
    let mut out = String::new();
    if !c.quiet {
        let _ = writeln!(
            out,
            "  {} v{}",
            paint("envora", "1;36"),
            env!("CARGO_PKG_VERSION")
        );
    }
    for p in std::iter::once(&r.project).chain(&r.members) {
        if !c.quiet {
            if p.scope != "." {
                out.push('\n')
            }
            wrapped(
                &mut out,
                &format!(
                    "{} {} {}",
                    p.name,
                    if p.scope == "." {
                        String::new()
                    } else {
                        format!("[{}]", p.scope)
                    },
                    p.stacks
                        .iter()
                        .map(|stack| match *stack {
                            "node" => "Node.js",
                            "rust" => "Rust",
                            "python" => "Python",
                            "docker" => "Docker",
                            "environment" => "Environment",
                            "config" => "Config",
                            s => s,
                        })
                        .collect::<Vec<_>>()
                        .join(" + ")
                ),
                2,
                width,
            );
        }
        let mut last = "";
        for d in r.diagnostics.iter().filter(|d| d.scope == p.scope) {
            if c.quiet && !matches!(d.status, Fail | Warn | Unknown) {
                continue;
            }
            if last.is_empty() && c.quiet && !r.members.is_empty() {
                wrapped(&mut out, &format!("[{}]", p.scope), 2, width);
            }
            if last != d.category {
                let title = match d.category {
                    "runtime" => "RUNTIMES",
                    "manager" => "PACKAGE MANAGERS",
                    _ => &d.category.to_uppercase(),
                };
                let _ = writeln!(out, "\n  {}", paint(title, "1;36"));
                last = d.category;
            }
            let (symbol, ascii, style) = match d.status {
                Pass => ("✓", "[OK]", "32"),
                Fail => ("✗", "[FAIL]", "31"),
                Warn => ("!", "[WARN]", "33"),
                Skip => ("·", "[SKIP]", "2"),
                Unknown => ("?", "[?]", "33"),
                Info => ("i", "[INFO]", "2"),
            };
            let tag = if c.ascii { ascii } else { symbol };
            let mut detail = d.message.clone();
            if !matches!(d.source.as_str(), "." | "PATH") {
                let _ = write!(detail, " ({})", d.source);
            }
            if c.verbose && d.source == "PATH" {
                detail.push_str(" (PATH)");
            }
            if c.verbose || matches!(d.status, Fail | Warn | Unknown) {
                let _ = write!(detail, " [{}]", d.code);
            }
            let start = tag.width() + 3;
            let col = start + 16.max(d.name.width() + 2);
            if col + detail.width() <= width {
                let _ = writeln!(
                    out,
                    "  {} {}{}{}",
                    paint(tag, style),
                    d.name,
                    " ".repeat(col - start - d.name.width()),
                    detail
                );
            } else {
                if start + d.name.width() <= width {
                    let _ = writeln!(out, "  {} {}", paint(tag, style), d.name);
                } else {
                    wrapped(&mut out, &format!("{tag} {}", d.name), 2, width)
                }
                wrapped(&mut out, &detail, 4, width);
            }
            if c.verbose
                && let Some((_, why)) = explanation(d.code)
            {
                wrapped(&mut out, why, 4, width);
            }
        }
    }
    out.push('\n');
    wrapped(&mut out, &summary(r), 2, width);
    let steps = suggestions(r);
    if !steps.is_empty() && !c.quiet {
        let _ = writeln!(out, "\n  {}", paint("NEXT STEPS", "1;36"));
        for (i, step) in steps.iter().enumerate() {
            if let Some((_, command)) = step.split_once("review and run ")
                && step.width() + 5 > width
            {
                wrapped(
                    &mut out,
                    &format!("{}. Review in a trusted checkout", i + 1),
                    2,
                    width,
                );
                wrapped(&mut out, command.trim_end_matches('.'), 5, width);
            } else {
                wrapped(&mut out, &format!("{}. {step}", i + 1), 2, width);
            }
        }
    }
    out
}

fn markdown(r: &Report) -> String {
    let mut out = format!("# Envora report\n\n{}\n", summary(r));
    for p in std::iter::once(&r.project).chain(&r.members) {
        // Indented code blocks keep project metadata inert, including HTML and backticks.
        let _ = writeln!(
            out,
            "\n## Project\n\n    {} [{}] {}\n",
            p.name,
            p.scope,
            p.stacks.join(", ")
        );
        for d in r.diagnostics.iter().filter(|d| d.scope == p.scope) {
            let _ = writeln!(
                out,
                "    {:?} {}  {}  {} ({})",
                d.status, d.code, d.name, d.message, d.source
            );
        }
    }
    let steps = suggestions(r);
    if !steps.is_empty() {
        out.push_str("\n## Next steps\n\n");
    }
    for step in steps {
        let _ = writeln!(out, "- {step}");
    }
    out
}

pub fn render(r: &Report, c: &Cli) -> Result<String, (u8, String)> {
    if c.json || matches!(c.format, Some(Format::Json)) {
        return serde_json::to_string_pretty(r)
            .map(|s| s + "\n")
            .map_err(|_| (3, "Cannot serialize report.".into()));
    }
    if matches!(c.format, Some(Format::Markdown)) {
        return Ok(markdown(r));
    }
    let (width, color) = presentation(c);
    Ok(terminal(r, c, width, color))
}
fn presentation(c: &Cli) -> (usize, bool) {
    let interactive = std::io::stdout().is_terminal() && c.output.is_none();
    let color = interactive
        && !c.no_color
        && std::env::var_os("NO_COLOR").is_none()
        && std::env::var("TERM").as_deref() != Ok("dumb");
    let width = if interactive {
        terminal_size::terminal_size().map(|(w, _)| usize::from(w.0))
    } else {
        None
    };
    (width.unwrap_or(100).clamp(40, 160), color)
}

pub fn comparison(report: &crate::diff::Comparison, c: &Cli) -> Result<String, (u8, String)> {
    use crate::diff::Severity::*;
    if c.json || matches!(c.format, Some(Format::Json)) {
        return serde_json::to_string_pretty(report)
            .map(|s| s + "\n")
            .map_err(|_| (3, "Cannot serialize comparison.".into()));
    }
    let md = matches!(c.format, Some(Format::Markdown));
    let (width, tty) = presentation(c);
    let color = tty && !md;
    let mut out = String::new();
    if md {
        out.push_str("# Envora comparison\n\n")
    } else if !c.quiet {
        let _ = writeln!(
            out,
            "  {}  Environment comparison",
            paint("envora", "1;36", color)
        );
    }
    let indent = if md { 4 } else { 2 };
    if !c.quiet || md {
        wrapped(
            &mut out,
            &format!("Baseline (-)  {}", report.baseline),
            indent,
            width,
        );
        wrapped(
            &mut out,
            &format!("Target   (+)  {}", report.target),
            indent,
            width,
        );
        wrapped(&mut out, report.identity_notice, indent, width);
    }
    let mut previous = "";
    let mut suggestions = Vec::new();
    for d in &report.differences {
        if c.quiet && !md && d.severity == Informational {
            continue;
        }
        let (tag, style) = match d.severity {
            Blocker => ("BLOCKER", "31"),
            Warning => ("WARNING", "33"),
            Informational => ("INFO", "36"),
            Incomparable => ("UNKNOWN", "2"),
        };
        if previous != tag {
            let _ = writeln!(out, "\n{}{}", " ".repeat(indent), paint(tag, style, color));
            previous = tag;
        }
        let scope = if d.scope == "." {
            String::new()
        } else {
            format!("[{}] ", d.scope)
        };
        let name = match d.name.as_str() {
            "node" if d.category == "runtimes" => "Node.js",
            "python" => "Python",
            other => other,
        };
        wrapped(
            &mut out,
            &format!("{scope}{} / {name}", d.category),
            indent + 2,
            width,
        );
        if d.before.is_some() || d.after.is_some() {
            for (sign, value) in [
                (if c.ascii || md { "-" } else { "−" }, &d.before),
                ("+", &d.after),
            ] {
                wrapped(
                    &mut out,
                    &format!("{sign} {}", value.as_deref().unwrap_or("Not recorded")),
                    indent + 4,
                    width,
                );
            }
        }
        wrapped(&mut out, d.reason, indent + 4, width);
        if let Some(step) = d.suggestion
            && !suggestions.contains(&step)
        {
            suggestions.push(step)
        }
    }
    let s = &report.summary;
    out.push('\n');
    if s.differences == 0 {
        wrapped(
            &mut out,
            if s.incomparable > 0 {
                "No differences found in comparable checks."
            } else {
                "No environment differences detected."
            },
            indent,
            width,
        );
    } else {
        wrapped(
            &mut out,
            &[
                (s.differences, "difference", "differences"),
                (s.blockers, "potential blocker", "potential blockers"),
                (s.warnings, "warning", "warnings"),
                (s.informational, "info", "info"),
            ]
            .into_iter()
            .filter(|(count, _, _)| *count != 0)
            .map(|(count, one, many)| format!("{count} {}", if count == 1 { one } else { many }))
            .collect::<Vec<_>>()
            .join(" / "),
            indent,
            width,
        );
    }
    if s.incomparable > 0 {
        wrapped(
            &mut out,
            &format!(
                "{} check{} could not be compared.",
                s.incomparable,
                if s.incomparable == 1 { "" } else { "s" }
            ),
            indent,
            width,
        )
    }
    if c.verbose {
        wrapped(
            &mut out,
            &format!("{} unchanged observations.", s.unchanged),
            indent,
            width,
        )
    }
    if !suggestions.is_empty() && (!c.quiet || md) {
        let _ = writeln!(
            out,
            "\n{}{}",
            " ".repeat(indent),
            paint("NEXT STEPS", "1;36", color)
        );
        for (i, suggestion) in suggestions.iter().enumerate() {
            wrapped(&mut out, &format!("{}. {suggestion}", i + 1), indent, width);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wraps_long_paths() {
        for width in [40, 60, 80, 100, 120, 160] {
            let mut out = String::new();
            wrapped(
                &mut out,
                &format!("C:\\work dir\\{} >=10.0.0 <20.0.0", "应用ø".repeat(90)),
                4,
                width,
            );
            assert!(out.lines().all(|l| l.width() <= width));
        }
    }
}
