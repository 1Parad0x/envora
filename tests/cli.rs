mod common;
use common::*;
use std::{fs, path::Path};
use tempfile::tempdir;
fn fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

#[test]
fn help_and_version() {
    let expected = format!("envora {}\n", env!("CARGO_PKG_VERSION"));
    assert_eq!(run(cli(Path::new(".")).arg("--version"), 0), expected);
    for args in [vec!["--help"], vec!["check", "--help"]] {
        assert!(run(cli(Path::new(".")).args(args), 0).contains("--strict"));
    }
    assert_eq!(
        run(cli(Path::new(".")).arg("version"), 0),
        run(cli(Path::new(".")).arg("--version"), 0)
    )
}
#[test]
fn explanations_are_complete() {
    let mut seen = std::collections::BTreeSet::new();
    for (code, title, _) in envora::model::CATALOG {
        assert!(seen.insert(code));
        assert!(run(cli(Path::new(".")).args(["explain", code]), 0).contains(title))
    }
    run(cli(Path::new(".")).args(["explain", "ED999"]), 2);
}
#[test]
fn completions() {
    for shell in ["bash", "fish", "zsh", "powershell"] {
        assert!(run(cli(Path::new(".")).args(["completions", shell]), 0).contains("envora"))
    }
}
#[test]
fn invalid_arguments() {
    for args in [
        vec!["port", "0"],
        vec!["port", "65536"],
        vec!["port", "-1"],
        vec!["--timeout", "0"],
        vec!["--json", "--format", "terminal"],
        vec!["--only", "node", "check", "--skip", "rust"],
        vec!["--quiet", "--verbose"],
    ] {
        run(cli(Path::new(".")).args(args), 2);
    }
}
#[test]
fn no_supported_project() {
    let d = tempdir().unwrap();
    assert!(has(
        &json(cli(d.path()).args(["check", "."]), 3),
        "ED053",
        "unknown"
    ));
    put(d.path(), "notes.txt", "hello");
    assert!(has(
        &json(cli(d.path()).args(["detect", "."]), 3),
        "ED053",
        "unknown"
    ));
    assert_eq!(
        json(cli(d.path()).args(["check", "missing-dir"]), 3)["exit_code"],
        3
    );
}
#[test]
fn upward_detection_and_boundary() {
    let d = tempdir().unwrap();
    put(d.path(), "package.json", "{}");
    put(d.path(), "src/nested/file", "");
    let nested = d.path().join("src/nested");
    assert_eq!(
        json(cli(&nested).arg("detect"), 0)["project"]["stacks"][0],
        "node"
    );
    json(cli(&nested).args(["detect", "."]), 3);
    put(&nested, ".git", "gitdir: nowhere");
    json(cli(&nested).arg("detect"), 3);
}
#[test]
fn multi_stack_and_scope_isolation() {
    let d = tempdir().unwrap();
    for f in [
        "package.json",
        "Cargo.toml",
        "compose.yml",
        "requirements.txt",
        "go.mod",
        "pom.xml",
        "composer.lock",
        "Gemfile",
    ] {
        put(d.path(), f, "")
    }
    assert_eq!(
        json(cli(d.path()).arg("detect"), 0)["project"]["stacks"]
            .as_array()
            .unwrap()
            .len(),
        8
    );
}
#[test]
fn workspace_skips_generated_and_nested_repositories() {
    let d = tempdir().unwrap();
    for file in [
        "apps/前 端/yarn.lock",
        "apps/api/pnpm-lock.yaml",
        "node_modules/app/package-lock.json",
        "target/Cargo.toml",
        "vendor/setup.py",
        "other/.git",
        "other/package.json",
        "apps/api/.env.example",
        "apps/前 端/.env",
    ] {
        put(d.path(), file, "ED_SCOPE_TEST=ok")
    }
    let v = json(cli(d.path()).args(["--recursive", "--no-exec"]), 0);
    assert_eq!(v["members"].as_array().unwrap().len(), 2);
    assert_eq!(v["members"][1]["scope"], "apps/前 端");
    assert!(has(&v, "ED021", "warn") && !has(&v, "ED011", "warn"));
    assert!(has(
        &json(
            cli(d.path()).args(["detect", ".", "--recursive", "--max-projects", "1"]),
            0
        ),
        "ED063",
        "unknown"
    ));
    json(
        cli(d.path()).args(["detect", ".", "--recursive", "--max-depth", "1"]),
        3,
    );
}
#[test]
fn node_conflict_and_strict() {
    let p = fixture("node-conflict");
    let v = json(cli(&p).arg("--no-exec"), 0);
    assert!(has(&v, "ED003", "warn"));
    json(cli(&p).args(["--strict", "--no-exec"]), 1);
}
#[test]
fn missing_runtime_no_cascade() {
    let d = tempdir().unwrap();
    put(
        d.path(),
        "package.json",
        r#"{"packageManager":"pnpm@9.0.0","dependencies":{"abc":"*"}} "#,
    );
    let v = json(cli(d.path()).env("PATH", ""), 1);
    assert!(has(&v, "ED001", "fail"));
    assert_eq!(v["summary"]["errors"], 1);
    assert!(!has(&v, "ED012", "warn"));
}
#[test]
fn manager_and_installation_hints() {
    let d = tempdir().unwrap();
    put(
        d.path(),
        "package.json",
        r#"{"packageManager":"npm@10.0.0","dependencies":{"abc":"*"}} "#,
    );
    let report = || run(cli(d.path()).arg("--no-exec"), 0);
    assert!(report().contains("npm install") && !report().contains("npm ci"));
    put(d.path(), "package-lock.json", "{}");
    assert!(report().contains("npm ci"));
    put(d.path(), "yarn.lock", "");
    put(d.path(), ".pnp.cjs", "");
    assert!(report().contains("ED011") && !report().contains("ED012"));
}
#[test]
fn python_uv_and_rust_workspace() {
    let v = json(cli(&fixture("python-uv")).arg("--no-exec"), 0);
    assert!(has(&v, "ED013", "info") && v.to_string().contains("uv sync"));
    let v = json(
        cli(&fixture("rust-workspace")).args(["--no-exec", "--recursive"]),
        0,
    );
    assert_eq!(v["members"][0]["scope"], "member");
    assert_eq!(v["summary"]["warnings"], 0);
    assert!(v.to_string().contains(">=1.80") && !v.to_string().contains("target directory"));
}
#[test]
fn malformed_files_preserve_other_results() {
    let d = tempdir().unwrap();
    fs::copy(
        fixture("malformed/package.json"),
        d.path().join("package.json"),
    )
    .unwrap();
    put(
        d.path(),
        "pyproject.toml",
        "[project]\nrequires-python='>=3.10'",
    );
    put(d.path(), "Cargo.toml", "[bad");
    let v = json(cli(d.path()).arg("--no-exec"), 0);
    assert!(has(&v, "ED050", "warn") && v.to_string().contains(">=3.10"));
}
#[test]
fn unknown_versions_not_fatal_by_default() {
    let d = tempdir().unwrap();
    put(d.path(), ".nvmrc", "lts/iron");
    let v = json(cli(d.path()).arg("--no-exec"), 0);
    assert!(has(&v, "ED051", "unknown") && !has(&v, "ED002", "fail"));
    json(cli(d.path()).args(["--no-exec", "--strict"]), 1);
}
#[test]
fn env_precedence_optional_and_empty() {
    let d = tempdir().unwrap();
    put(
        d.path(),
        ".envora.toml",
        "[environment]\nrequired=['ED_USER','ED_EMPTY']\noptional=['ED_MAYBE']",
    );
    put(d.path(), ".env", "ED_USER=\nED_EMPTY=\"\"\nED_EMPTY=\n");
    let v = json(cli(d.path()).arg("env").env("ED_USER", "synthetic"), 1);
    assert!(
        has(&v, "ED023", "warn")
            && has(&v, "ED022", "fail")
            && has(&v, "ED021", "info")
            && has(&v, "ED024", "pass")
    );
    assert_eq!(v["summary"]["errors"], 1);
}
#[test]
fn template_without_file_checks_shell() {
    let d = tempdir().unwrap();
    put(d.path(), ".env.sample", "ED_SUPPLIED=x");
    let v = json(cli(d.path()).env("ED_SUPPLIED", "set"), 0);
    assert!(has(&v, "ED020", "info") && has(&v, "ED024", "pass"));
    assert_eq!(v["summary"]["warnings"], 0);
}
#[test]
fn config_and_cli_precedence() {
    let d = tempdir().unwrap();
    put(
        d.path(),
        ".envora.toml",
        "[runtimes]\nnode='>=21'\n[checks]\nnode=false",
    );
    assert!(!run(cli(d.path()).arg("--no-exec"), 0).contains(">=21"));
    assert!(run(cli(d.path()).args(["--only", "node", "--no-exec"]), 0).contains(">=21"));
    put(
        d.path(),
        "custom.toml",
        "[environment]\ntemplate='.env.absent'",
    );
    assert!(has(
        &json(cli(d.path()).args(["--config", "custom.toml"]), 0),
        "ED020",
        "warn"
    ));
}
#[test]
fn init_preview_refusal_and_export() {
    let d = tempdir().unwrap();
    put(d.path(), ".env.example", "ED_VAR=synthetic");
    let file = d.path().join(".envora.toml");
    let preview = run(cli(d.path()).args(["init", "--dry-run"]), 0);
    assert!(!file.exists() && !preview.contains("synthetic"));
    run(cli(d.path()).arg("init"), 0);
    run(cli(d.path()).arg("init"), 3);
    assert_eq!(fs::read_to_string(file).unwrap(), preview);
    for code in [0, 3] {
        run(
            cli(d.path()).args(["--format", "markdown", "--output", "report.md"]),
            code,
        );
    }
    assert!(
        fs::read_to_string(d.path().join("report.md"))
            .unwrap()
            .contains("# Envora")
    );
}
#[test]
fn text_modes() {
    let p = fixture("node-conflict");
    let ascii = run(cli(&p).args(["--ascii", "--no-exec", "--no-color"]), 0);
    assert!(ascii.contains("[WARN]") && !ascii.contains('\x1b'));
    assert!(!run(cli(&p).args(["--quiet", "--no-exec"]), 0).contains("NEXT STEPS"));
    assert!(
        run(cli(&p).args(["--verbose", "--no-exec"]), 0).contains("Reconcile the listed sources")
    );
}
#[test]
fn demo_fixture() {
    let v = json(cli(&fixture("../../examples/orbit")).arg("--no-exec"), 0);
    assert!(has(&v, "ED012", "warn") && has(&v, "ED021", "warn"));
    assert!(v.to_string().contains(">=18 <20"));
}

#[test]
fn json_argument_error() {
    let v = json(cli(Path::new(".")).args(["port", "65536"]), 2);
    assert_eq!(v["exit_code"], 2);
}

#[test]
fn conflicting_manager_override() {
    let d = tempdir().unwrap();
    put(
        d.path(),
        "package.json",
        r#"{"packageManager":"yarn@4.1.0","dependencies":{"one":"*"}}"#,
    );
    put(
        d.path(),
        ".envora.toml",
        "[project]\npackage_manager='pnpm'",
    );
    let v = json(cli(d.path()).arg("--no-exec"), 0);
    assert!(has(&v, "ED011", "warn"));
    assert!(v.to_string().contains("pnpm install") && !v.to_string().contains("4.1.0"));
}

#[test]
fn tool_version_sources_are_independent() {
    let d = tempdir().unwrap();
    put(d.path(), ".tool-versions", "nodejs 20.0.0\npython 3.11.0");
    put(d.path(), ".mise.toml", "[tools]\nnode='22'");
    let v = json(cli(d.path()).arg("--no-exec"), 0);
    assert!(has(&v, "ED003", "warn"));
    assert!(v.to_string().contains("==3.11.0"));
}

#[test]
fn active_virtual_env_is_only_a_hint() {
    let d = tempdir().unwrap();
    put(d.path(), "requirements.txt", "-r ../outside.txt");
    put(d.path(), ".venv/pyvenv.cfg", "");
    let v = json(
        cli(d.path())
            .env(
                "VIRTUAL_ENV",
                d.path().canonicalize().unwrap().join(".venv"),
            )
            .arg("--no-exec"),
        0,
    );
    assert!(v.to_string().contains("selected via VIRTUAL_ENV"));
    assert_eq!(v["summary"]["passed"], 0);
}

#[test]
fn empty_values_without_template() {
    let d = tempdir().unwrap();
    put(d.path(), ".env", "ED_EMPTY_UNLISTED=\nED_PRESENT=synthetic");
    let v = json(cli(d.path()).arg("env"), 0);
    assert!(has(&v, "ED022", "warn") && !v.to_string().contains("synthetic"));
}

#[test]
fn quiet_retains_scope() {
    let d = tempdir().unwrap();
    put(d.path(), "apps/api/.env.sample", "ED_QUIET_TEST=");
    let out = run(
        cli(d.path()).args(["check", ".", "--recursive", "--quiet"]),
        0,
    );
    assert!(out.contains("apps/api") && out.contains("ED_QUIET_TEST"));
}

#[test]
fn config_and_snapshot_in_unicode_checkout() {
    let base = tempdir().unwrap();
    let dir = base.path().join("Žilina проект 1");
    put(
        &dir,
        ".envora.toml",
        "[environment]\r\nrequired=['ENVORA_REQUIRED']\r\n",
    );
    put(&dir, ".env", "ENVORA_REQUIRED=synthetic-value\r\n");
    let snapshot = json(cli(&dir).arg("snapshot").env_remove("ENVORA_REQUIRED"), 0);
    assert_eq!(snapshot["kind"], "envora.snapshot");
    assert_eq!(snapshot["envora_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(snapshot["scopes"][0]["checks"][0]["state"], "present");
    assert!(!snapshot.to_string().contains("synthetic-value"));
    put(&dir, "baseline.json", &snapshot.to_string());
    let diff = json(
        cli(&dir)
            .args(["diff", "baseline.json", "--strict"])
            .env_remove("ENVORA_REQUIRED"),
        0,
    );
    assert_eq!(diff["kind"], "envora.diff");
    assert_eq!(diff["summary"]["differences"], 0);
}
