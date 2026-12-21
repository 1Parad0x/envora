mod common;
use common::*;
use std::fs;
use tempfile::tempdir;
const SECRET: &str = "ED_DO_NOT_PRINT_78033";
#[test]
fn secrets_absent_from_all_formats() {
    let d = tempdir().unwrap();
    put(
        d.path(),
        ".env.example",
        &format!("ED_URL={SECRET}\nED_SECRET=\nED_PROCESS=\nED_BROKEN="),
    );
    put(
        d.path(),
        ".env",
        &format!(
            "ED_SECRET='{SECRET}\nINNER={SECRET}'\nED_URL=https://name:{SECRET}@invalid\nED_BROKEN=\"{SECRET}"
        ),
    );
    put(
        d.path(),
        "compose.yaml",
        &format!("services:\n  app:\n    environment:\n      KEY: ${{ED_MISSING:?{SECRET}}}\n"),
    );
    put(d.path(), "pyproject.toml", &format!("[bad\n{SECRET}"));
    put(
        d.path(),
        "package.json",
        &format!(r#"{{"scripts":{{"test":"{SECRET}"}},"engines":{{"node":"{SECRET}"}}}}"#),
    );
    for fmt in ["json", "terminal", "markdown"] {
        let out = cli(d.path())
            .env("ED_PROCESS", SECRET)
            .args(["--no-exec", "--no-network", "--verbose", "--format", fmt])
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&out.stdout).contains("ED_PROCESS"));
        for bytes in [&out.stdout, &out.stderr] {
            let text = String::from_utf8_lossy(bytes);
            assert!(!text.contains(SECRET) && !text.contains("INNER"));
        }
    }
}
#[test]
fn invalid_config_rejects_hooks_paths_and_remote_hosts() {
    let d = tempdir().unwrap();
    for config in [
        "hook='run'",
        "[checks]\npythn=true",
        "[environment]\nfiles=['../.env']",
        "[environment]\nrequired=['A']\noptional=['A']",
        "[[services]]\nname='app'\nport=80\nhost='example.invalid'",
        "[[ports]]\nport=0\nexpect='free'",
        "[project]\nname=ED_DO_NOT_PRINT_78033",
    ] {
        put(d.path(), ".envora.toml", config);
        let v = json(&mut cli(d.path()), 2);
        assert!(v["error"].is_string() && !v.to_string().contains(SECRET))
    }
}
#[test]
fn control_codes_html_and_links_are_inert() {
    let d = tempdir().unwrap();
    put(
        d.path(),
        "package.json",
        r#"{"name":"\u001b[31m\n\u202e<img>[click](bad)"}"#,
    );
    for fmt in ["terminal", "json", "markdown"] {
        let out = run(cli(d.path()).args(["--format", fmt, "--no-exec"]), 0);
        assert!(!out.contains(['\x1b', '\u{202e}']) && !out.contains("\\u001b"));
        if fmt == "markdown" {
            assert!(
                out.lines()
                    .find(|line| line.contains("<img>"))
                    .unwrap()
                    .starts_with("    ")
            )
        }
    }
}
#[test]
fn oversized_and_non_utf8_files() {
    let d = tempdir().unwrap();
    put(d.path(), "package.json", &"a".repeat(512 * 1024 + 1));
    fs::write(d.path().join(".env"), [0xff]).unwrap();
    let v = json(cli(d.path()).arg("--no-exec"), 0);
    assert_eq!(v["summary"]["unknown"], 2);
    assert!(has(&v, "ED052", "unknown"));
}
#[test]
fn project_code_never_runs() {
    let d = tempdir().unwrap();
    let marker = d.path().join("unwanted");
    put(
        d.path(),
        "package.json",
        r#"{"scripts":{"postinstall":"touch unwanted","dev":"touch unwanted"}}"#,
    );
    put(d.path(), "setup.py", "open('unwanted','w')");
    put(d.path(), ".env", "ED_KEY=$(touch unwanted)");
    put(d.path(), ".env.example", "ED_KEY=");
    put(
        d.path(),
        "build.rs",
        "fn main(){std::fs::write(\"unwanted\",\"\").unwrap();}",
    );
    put(d.path(), "Cargo.toml", "[package]\nname='app'");
    let v = json(cli(d.path()).arg("--no-exec"), 0);
    assert!(has(&v, "ED024", "pass") && !marker.exists());
}
#[cfg(unix)]
#[test]
fn rejects_repo_executables_and_links() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let d = tempdir().unwrap();
    let root = d.path().join("checkout");
    put(&root, "package.json", "{}");
    put(&root, ".git", "gitdir: ...");
    let marker = d.path().join("unwanted");
    let script = format!("#!/bin/sh\ntouch '{}'\n", marker.display());
    for name in ["node", "node_modules/.bin/node", ".venv/bin/python3"] {
        put(&root, name, &script);
        fs::set_permissions(root.join(name), fs::Permissions::from_mode(0o755)).unwrap();
    }
    put(&root, "setup.py", &script);
    symlink(root.join("node"), d.path().join("node")).unwrap();
    let path = std::env::join_paths([
        root.clone(),
        root.join(".venv/bin"),
        root.join("node_modules/.bin"),
        d.path().to_owned(),
    ])
    .unwrap();
    let v = json(cli(&root).env("PATH", path), 0);
    assert!(has(&v, "ED062", "unknown") && !marker.exists());
}
#[cfg(unix)]
#[test]
fn symlink_loop_and_escape() {
    use std::os::unix::fs::symlink;
    let d = tempdir().unwrap();
    let outside = tempdir().unwrap();
    put(outside.path(), ".env", "ED_PRIVATE=x");
    put(d.path(), ".env.example", "ED_PRIVATE=");
    symlink(d.path(), d.path().join("loop")).unwrap();
    symlink(outside.path(), d.path().join("other")).unwrap();
    symlink(outside.path().join(".env"), d.path().join(".env")).unwrap();
    let v = json(cli(d.path()).arg("--recursive"), 0);
    assert!(has(&v, "ED052", "unknown") && !has(&v, "ED024", "pass"));
    assert_eq!(v["members"].as_array().unwrap().len(), 0);
    symlink(outside.path().join("unused"), d.path().join(".envora.toml")).unwrap();
    run(cli(d.path()).arg("init"), 3);
    assert!(!outside.path().join("unused").exists());
}
#[cfg(unix)]
#[test]
fn no_exec_prevents_valid_external_probe() {
    use std::os::unix::fs::symlink;
    let d = tempdir().unwrap();
    put(d.path(), "app/package.json", "{}");
    symlink(std::env::current_exe().unwrap(), d.path().join("node")).unwrap();
    let v = json(
        cli(&d.path().join("app"))
            .arg("--no-exec")
            .env("PATH", d.path()),
        0,
    );
    assert_eq!(v["summary"]["skipped"], 1);
    assert_eq!(v["summary"]["unknown"], 0);
}

#[test]
fn suspicious_labels_are_redacted() {
    let d = tempdir().unwrap();
    put(
        d.path(),
        "package.json",
        &format!(r#"{{"name":"https://user:{SECRET}@example.invalid"}}"#),
    );
    for fmt in ["json", "terminal", "markdown"] {
        let text = run(
            cli(d.path()).args(["check", ".", "--no-exec", "--format", fmt]),
            0,
        );
        assert!(text.contains("[redacted]") && !text.contains(SECRET));
    }
}
#[cfg(unix)]
#[test]
fn non_executable_is_denied_not_missing() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempdir().unwrap();
    put(d.path(), "app/package.json", "{}");
    put(d.path(), "node", "dummy");
    fs::set_permissions(d.path().join("node"), fs::Permissions::from_mode(0o600)).unwrap();
    let v = json(cli(&d.path().join("app")).env("PATH", d.path()), 0);
    assert!(has(&v, "ED061", "unknown") && !has(&v, "ED001", "fail"));
}
#[cfg(windows)]
#[test]
fn windows_command_wrappers_are_never_invoked_for_node() {
    let d = tempdir().unwrap();
    put(d.path(), "app/package.json", "{}");
    put(d.path(), "node.cmd", "@echo unsafe>unwanted\r\n");
    let v = json(cli(&d.path().join("app")).env("PATH", d.path()), 1);
    assert!(has(&v, "ED001", "fail"));
    assert!(!d.path().join("app/unwanted").exists());
}
