//! Synthetic checkouts generated per test so no local state is shared.
mod common;
use common::*;
use std::fs;
use tempfile::tempdir;

#[test]
fn typescript_frontend() {
    let d = tempdir().unwrap();
    put(
        d.path(),
        "package.json",
        r#"{"engines":{"node":">=22"},"devDependencies":{"typescript":"^5.6.0"}}"#,
    );
    put(d.path(), "tsconfig.json", "{}");
    put(d.path(), "package-lock.json", r#"{"lockfileVersion":3}"#);
    put(d.path(), ".env.example", "ED_FRONTEND_TOKEN=\n");
    put(
        d.path(),
        ".envora.toml",
        "[environment]\nrequired=['ED_FRONTEND_TOKEN']",
    );
    let v = json(
        cli(d.path())
            .arg("--no-exec")
            .env_remove("ED_FRONTEND_TOKEN"),
        1,
    );
    assert!(has(&v, "ED021", "fail") && has(&v, "ED012", "warn"));
    assert!(v.to_string().contains("npm ci") && v.to_string().contains(">=22"));
}
#[test]
fn full_stack() {
    let d = tempdir().unwrap();
    put(
        d.path(),
        "package.json",
        r#"{"workspaces":["frontend","backend"]}"#,
    );
    put(d.path(), "frontend/package.json", r#"{"name":"web"}"#);
    put(
        d.path(),
        "backend/pyproject.toml",
        "[project]\nname='api'\nrequires-python='>=3.11'",
    );
    put(d.path(), ".env.example", "ED_APP_URL=\n");
    put(
        d.path(),
        "compose.yaml",
        "services:\n  db: {image: postgres, ports: ['5432:5432']}\n  cache: {image: redis, ports: ['6379:6379']}",
    );
    put(
        d.path(),
        ".envora.toml",
        "[[ports]]\nport=3100\nexpect='free'",
    );
    let v = json(
        cli(d.path()).args(["snapshot", "--recursive", "--no-network", "--no-exec"]),
        0,
    );
    assert_eq!(v["scopes"].as_array().unwrap().len(), 3);
    for key in [
        "tcp:3100",
        "postgresql:5432",
        "redis:6379",
        "ED_APP_URL",
        "python",
        "node",
    ] {
        assert!(v.to_string().contains(key))
    }
}
#[test]
fn mixed_workspace_with_inherited_minimum() {
    let d = tempdir().unwrap();
    put(
        d.path(),
        "Cargo.toml",
        "[workspace]\nmembers=['crates/core']\n[workspace.package]\nrust-version='1.85'",
    );
    put(d.path(), "Cargo.lock", "version = 4");
    put(
        d.path(),
        "crates/core/Cargo.toml",
        "[package]\nname='core'\nrust-version.workspace=true",
    );
    put(
        d.path(),
        "package.json",
        r#"{"workspaces":["apps/*"],"engines":{"node":">=18"}}"#,
    );
    put(d.path(), "pnpm-lock.yaml", "lockfileVersion: '9.0'");
    put(
        d.path(),
        "apps/demo/package.json",
        r#"{"engines":{"node":"^22.0.0"}}"#,
    );
    let v = json(cli(d.path()).args(["--recursive", "--no-exec"]), 0);
    assert!(!has(&v, "ED003", "warn"));
    assert!(
        v["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["scope"] == "crates/core" && d["required"] == ">=1.85")
    );
}
#[test]
fn static_site_extension_and_new_repository() {
    let d = tempdir().unwrap();
    for file in [
        "README.md",
        ".gitignore",
        "index.html",
        "style.css",
        "app.js",
        "manifest.json",
    ] {
        put(
            d.path(),
            file,
            if file == "manifest.json" {
                r#"{"manifest_version":3,"name":"Orbit"}"#
            } else {
                ""
            },
        );
        let v = json(cli(d.path()).args(["check", "."]), 3);
        assert!(has(&v, "ED053", "unknown") && !has(&v, "ED001", "fail"));
    }
    put(
        d.path(),
        "package.json",
        r#"{"devDependencies":{"eslint":"^9"}}"#,
    );
    let v = json(cli(d.path()).arg("--no-exec"), 0);
    assert!(has(&v, "ED012", "warn") && !v.to_string().contains("listener"));
}
#[test]
fn python_with_uv_and_local_venv() {
    let d = tempdir().unwrap();
    put(
        d.path(),
        "pyproject.toml",
        "[project]\nrequires-python='~=3.11'",
    );
    put(d.path(), ".venv/pyvenv.cfg", "");
    put(d.path(), "uv.lock", "version=1");
    let v = json(cli(d.path()).args(["snapshot", "--no-exec"]), 0);
    let text = v.to_string();
    assert!(text.contains("local") && text.contains("uv") && text.contains("~=3.11"));
}
#[test]
fn fresh_rust_library() {
    let d = tempdir().unwrap();
    put(
        d.path(),
        "Cargo.toml",
        "[package]\nname='sample'\nversion='0.1.0'\n[lib]",
    );
    put(d.path(), "src/lib.rs", "pub struct Demo;");
    let v = json(cli(d.path()).arg("--no-exec"), 0);
    assert_eq!(v["summary"]["warnings"], 0);
    assert_eq!(v["summary"]["errors"], 0);
    assert!(!d.path().join("target").exists() && !d.path().join("Cargo.lock").exists());
}
#[test]
fn shared_installation_but_separate_templates() {
    let d = tempdir().unwrap();
    put(d.path(), "package.json", r#"{"workspaces":["apps/*"]}"#);
    put(d.path(), "yarn.lock", "");
    put(d.path(), ".pnp.cjs", "throw new Error()");
    for key in ["api", "web"] {
        put(
            d.path(),
            &format!("apps/{key}/package.json"),
            r#"{"dependencies":{"shared":"workspace:*"}}"#,
        );
        put(
            d.path(),
            &format!("apps/{key}/.env.example"),
            "ED_SHARED=\n",
        );
    }
    put(d.path(), "apps/web/.env", "ED_SHARED=example");
    for i in 0..50 {
        put(
            d.path(),
            &format!("node_modules/fake-{i}/package.json"),
            "invalid",
        )
    }
    let v = json(cli(d.path()).args(["--recursive", "--no-exec"]), 0);
    assert_eq!(v["members"].as_array().unwrap().len(), 2);
    assert!(!has(&v, "ED012", "warn") && !has(&v, "ED011", "warn"));
    assert_eq!(v["summary"]["warnings"], 1);
    assert!(
        v["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["scope"] == "apps/api" && d["code"] == "ED021")
    );
}
#[test]
fn compose_only_with_internal_service() {
    let d = tempdir().unwrap();
    put(
        d.path(),
        "compose.yml",
        "services:\n  db: {image: postgres, expose: [5432]}\n  api:\n    image: app\n    ports: ['8000:80']\n    environment: ['KEY=${ED_COMPOSE_KEY:?needed}']",
    );
    let v = json(cli(d.path()).args(["--no-exec", "--no-network"]), 1);
    assert!(has(&v, "ED021", "fail") && !v.to_string().contains("5432"));
    assert_eq!(v["project"]["stacks"], serde_json::json!(["docker"]));
}
#[test]
fn config_uniqueness_and_missing_files() {
    let d = tempdir().unwrap();
    for bad in [
        "[environment]\nrequired=['X','X']",
        "[environment]\nfiles=['.env','.env']",
        "[[services]]\nname='x'\nport=1\n[[services]]\nname='x'\nport=1",
    ] {
        put(d.path(), ".envora.toml", bad);
        json(&mut cli(d.path()), 2);
    }
    put(
        d.path(),
        ".envora.toml",
        "[environment]\nfiles=['.env.dev']",
    );
    assert!(has(&json(&mut cli(d.path()), 0), "ED020", "warn"));
    fs::write(d.path().join(".env.dev"), "K=synthetic").unwrap();
    assert!(!has(&json(&mut cli(d.path()), 0), "ED020", "warn"));
}
