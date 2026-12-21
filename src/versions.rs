use crate::{
    model::{Scope, Status::*},
    process::Probe,
};
use nodejs_semver::Range;
use pep440_rs::{Version as PythonVersion, VersionSpecifiers};
use semver::Version;

pub enum Rule {
    Node(Range),
    Python(VersionSpecifiers),
    Minimum(Version),
    Pin(Version),
    Unsupported,
}
pub struct Requirement {
    pub source: &'static str,
    pub(crate) text: String,
    rule: Rule,
}

// Restrict pre-release tags to public release channels. Arbitrary build
// metadata from a file or probe must never be copied into a snapshot.
pub fn valid_version(tool: &str, v: &str) -> bool {
    if v.is_empty() || v.len() > 64 || !v.is_ascii() {
        return false;
    }
    if matches!(tool, "python" | "python3") {
        return v
            .bytes()
            .all(|c| c.is_ascii_digit() || b".abrc".contains(&c))
            && v.parse::<PythonVersion>()
                .is_ok_and(|n| n.release().len() == 3 && n.to_string() == v);
    }
    let Ok(ver) = Version::parse(v) else {
        return false;
    };
    if !ver.build.is_empty() {
        return false;
    }
    if ver.pre.is_empty() {
        return true;
    }
    let mut parts = ver.pre.split('.');
    matches!(
        parts.next(),
        Some("alpha" | "beta" | "rc" | "nightly" | "dev")
    ) && parts.all(|n| n.bytes().all(|c| c.is_ascii_digit()))
}

fn safe(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= 160
        && raw
            .bytes()
            .all(|c| c.is_ascii_digit() || b" .!<>=~^|*xXv,-abrcelpth".contains(&c))
        && raw
            .split(|c: char| !c.is_ascii_digit())
            .all(|n| n.len() <= 9)
}

// Enforce a conservative numeric grammar before using npm range semantics.
// In particular, do not let the loose parser silently drop a bad upper bound.
fn numeric_part(raw: &str) -> bool {
    let value = raw.strip_prefix('v').unwrap_or(raw);
    if value.contains('-') {
        return valid_version("node", value);
    }
    let mut wildcard = false;
    value.split('.').count() <= 3
        && value.split('.').all(|field| {
            if matches!(field, "x" | "X" | "*") {
                wildcard = true;
                true
            } else {
                !wildcard && !field.is_empty() && field.bytes().all(|c| c.is_ascii_digit())
            }
        })
}
fn valid_clause(raw: &str) -> bool {
    let words = raw.split_ascii_whitespace().collect::<Vec<_>>();
    if let [lo, "-", hi] = words.as_slice() {
        return numeric_part(lo) && numeric_part(hi);
    }
    let mut iter = words.iter().copied();
    if words.is_empty() {
        return false;
    }
    while let Some(word) = iter.next() {
        let rest = [">=", "<=", ">", "<", "=", "~", "^"]
            .iter()
            .find_map(|op| word.strip_prefix(op))
            .unwrap_or(word);
        let value = if rest.is_empty() {
            iter.next().unwrap_or("")
        } else {
            rest
        };
        if !numeric_part(value) {
            return false;
        }
    }
    true
}

impl Requirement {
    fn new(source: &'static str, text: &str, rule: Rule) -> Self {
        Self {
            source,
            text: if matches!(rule, Rule::Unsupported) {
                "unsupported".into()
            } else {
                text.into()
            },
            rule,
        }
    }
    pub fn node(source: &'static str, text: &str) -> Self {
        let raw = text.trim();
        // npm parsers may discard invalid comparators in loose mode.
        let valid = safe(raw) && raw.split("||").all(valid_clause);
        Self::new(
            source,
            raw,
            if valid {
                Range::parse(raw)
                    .map(Rule::Node)
                    .unwrap_or(Rule::Unsupported)
            } else {
                Rule::Unsupported
            },
        )
    }
    pub fn python(source: &'static str, text: &str, pin: bool) -> Self {
        let raw = text.trim();
        let spec = if pin && raw.split('.').count() < 3 {
            format!("=={raw}.*")
        } else if pin {
            format!("=={raw}")
        } else {
            raw.to_owned()
        };
        let rule = if safe(raw)
            && !raw.contains('+')
            && raw
                .bytes()
                .all(|b| b.is_ascii_digit() || b" .!<>=~*,abrc".contains(&b))
        {
            spec.parse::<VersionSpecifiers>()
                .ok()
                .filter(|v| !v.is_empty())
                .map(Rule::Python)
        } else {
            None
        };
        Self::new(source, &spec, rule.unwrap_or(Rule::Unsupported))
    }
    pub fn rust(source: &'static str, text: &str, pin: bool) -> Self {
        let raw = text.trim();
        let version = if raw.matches('.').count() == 1 && !pin {
            format!("{raw}.0")
        } else {
            raw.to_owned()
        };
        let rule = Version::parse(&version)
            .ok()
            .filter(|v| v.pre.is_empty() && v.build.is_empty())
            .map(if pin { Rule::Pin } else { Rule::Minimum });
        let spec = if pin { raw.into() } else { format!(">={raw}") };
        Self::new(source, &spec, rule.unwrap_or(Rule::Unsupported))
    }
    pub(crate) fn matches(&self, v: &str) -> Option<bool> {
        Some(match &self.rule {
            Rule::Node(r) => r.satisfies(&v.parse().ok()?),
            Rule::Python(r) => r.contains(&v.parse::<PythonVersion>().ok()?),
            Rule::Minimum(r) => Version::parse(v).ok()? >= *r,
            Rule::Pin(r) => Version::parse(v).ok()? == *r,
            Rule::Unsupported => return None,
        })
    }
    pub(crate) fn contradicts(&self, other: &Self) -> bool {
        match (&self.rule, &other.rule) {
            (Rule::Node(a), Rule::Node(b)) => !a.allows_any(b),
            (Rule::Python(a), Rule::Python(b)) => {
                // Only infer a contradiction for an explicit, fully pinned release.
                [(a, b), (b, a)].into_iter().any(|(pins, other)| {
                    pins.iter().any(|p| {
                        *p.operator() == pep440_rs::Operator::Equal && !other.contains(p.version())
                    })
                })
            }
            (Rule::Pin(v), _) => other.matches(&v.to_string()) == Some(false),
            (_, Rule::Pin(v)) => self.matches(&v.to_string()) == Some(false),
            _ => false,
        }
    }
}

pub fn evaluate(
    s: &mut Scope,
    name: &str,
    probe: Probe,
    requirements: &[Requirement],
    manager: bool,
    required: bool,
) {
    let category = if manager { "manager" } else { "runtime" };
    let mut fact = crate::snapshot::Fact::tool(
        if manager {
            crate::snapshot::Group::Managers
        } else {
            crate::snapshot::Group::Runtimes
        },
        match name {
            "Node.js" => "node",
            "Python" => "python",
            "Cargo" => "cargo",
            other => other,
        },
        &probe,
        required,
    );
    fact.requirements = requirements.iter().map(|r| r.text.clone()).collect();
    fact.requirements.sort();
    fact.requirements.dedup();
    s.project.facts.push(fact);
    let mut compared = false;
    for (i, r) in requirements.iter().enumerate() {
        for o in &requirements[..i] {
            if r.contradicts(o) {
                s.push(
                    "ED003",
                    category,
                    name,
                    Warn,
                    &format!("Conflicting requirements {} and {}.", o.text, r.text),
                    &format!("{}, {}", o.source, r.source),
                )
                .suggestion = Some("Reconcile the declared versions.");
            }
        }
        if matches!(r.rule, Rule::Unsupported) {
            s.push(
                "ED051",
                category,
                name,
                Unknown,
                "Cannot compare this version declaration offline.",
                r.source,
            );
        } else if let Probe::Version(v) = &probe
            && let Some(ok) = r.matches(v)
        {
            let d = s.push(
                if ok { "ED000" } else { "ED002" },
                category,
                name,
                if ok {
                    Pass
                } else if required {
                    Fail
                } else {
                    Warn
                },
                &format!(
                    "{v} {} {}",
                    if ok { "satisfies" } else { "does not satisfy" },
                    r.text
                ),
                r.source,
            );
            d.detected = Some(v.clone());
            d.required = Some(r.text.clone());
            if !ok {
                d.suggestion = Some("Select a compatible version in your version manager.")
            }
            compared = true;
        } else {
            s.push(
                "ED004",
                category,
                name,
                Info,
                &format!("Requires {}", r.text),
                r.source,
            )
            .required = Some(r.text.clone());
        }
    }
    if compared {
        return;
    }
    let (code, status, detail) = match &probe {
        Probe::Version(v) => ("ED000", Pass, v.as_str()),
        Probe::Absent => (
            if manager { "ED010" } else { "ED001" },
            if required { Fail } else { Warn },
            "Not found on PATH.",
        ),
        Probe::Present if requirements.is_empty() => ("ED000", Pass, "Launcher found on PATH."),
        Probe::Present => ("ED062", Unknown, "Launcher found. Version unverified."),
        Probe::Unsafe => ("ED062", Unknown, "No safe version result."),
        Probe::Timeout => ("ED060", Unknown, "Version probe timed out."),
        Probe::Denied => ("ED061", Unknown, "Access denied."),
        Probe::Disabled => ("ED000", Skip, "Execution disabled."),
    };
    let d = s.push(code, category, name, status, detail, "PATH");
    if let Probe::Version(v) = probe {
        d.detected = Some(v)
    } else if probe == Probe::Absent {
        d.suggestion = Some(if manager {
            "Check the package manager installation and PATH."
        } else {
            "Install or activate the required runtime and check PATH."
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mismatch_carries_evidence() {
        let mut s = Scope::default();
        evaluate(
            &mut s,
            "Node.js",
            Probe::Version("20.11.0".into()),
            &[Requirement::node("package.json", ">=22")],
            false,
            true,
        );
        let d = &s.diagnostics[0];
        assert_eq!(
            (d.code, d.source.as_str(), d.status),
            ("ED002", "package.json", Fail)
        );
        assert_eq!(d.detected.as_deref(), Some("20.11.0"));
        assert_eq!(d.required.as_deref(), Some(">=22"));
    }
    #[test]
    fn npm_ranges() {
        for (range, v, ok) in [
            (">=18", "18.0.0", true),
            (">=20.10.0", "20.9.9", false),
            ("^20.0.0", "21.0.0", false),
            ("~22.5.0", "22.5.9", true),
            ("18", "18.1.0", true),
            (">=22.0.0-rc.1", "22.0.0-rc.2", true),
            (">=22", "22.1.0-rc.1", false),
            ("18.x", "18.9.0", true),
            ("20 || 22", "21.0.0", false),
            ("20 || 22", "22.3.4", true),
            (">=18 <23", "23.0.0", false),
            ("20.10.0 - 22.0.0", "22.0.0", true),
            ("20.0.0", "20.0.1", false),
        ] {
            assert_eq!(Requirement::node("", range).matches(v), Some(ok), "{range}")
        }
    }
    #[test]
    fn unsupported() {
        for range in [
            "lts/iron",
            "wrong",
            "",
            ">=22 junk",
            "2 ||",
            "1.2.3.4",
            ">=20 <",
            "1 -",
            "1.x.2",
        ] {
            assert_eq!(
                Requirement::node("", range).matches("21.0.0"),
                None,
                "{range}"
            );
        }
        assert_eq!(
            Requirement::python("", "^3.11", false).matches("3.12.0"),
            None
        );
    }
    #[test]
    fn pep440() {
        assert_eq!(
            Requirement::python("", "==3.14.0rc1", false).matches("3.14.0rc1"),
            Some(true)
        );
        assert!(
            Requirement::python("", "3.10.1", true)
                .contradicts(&Requirement::python("", ">=3.12", false))
        );
        for (range, ok) in [
            (">=3.10", true),
            (">=3.11,<3.14", true),
            ("~=3.12", true),
            ("==3.12.*", true),
            ("!=3.12.4", false),
            ("<=3.12.3", false),
        ] {
            assert_eq!(
                Requirement::python("", range, false).matches("3.12.4"),
                Some(ok)
            )
        }
    }
    #[test]
    fn rust_minimum_and_pin() {
        let min = Requirement::rust("", "1.82", false);
        assert_eq!(min.matches("1.81.9"), Some(false));
        assert_eq!(min.matches("2.0.0"), Some(true));
        assert!(min.contradicts(&Requirement::rust("", "1.81.0", true)));
    }
}
