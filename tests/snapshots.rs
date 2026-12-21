mod common;
use common::*;
use envora::snapshot::Snapshot;
use serde_json::{Value, json};
use std::{fs, net::TcpListener, path::Path};
use tempfile::tempdir;
const SECRET: &str = "ED_SYNTHETIC_98bdc39_UNSHAREABLE";
const BASE: &str = include_str!("../examples/comparison/working.json");

fn baseline() -> Value {
    serde_json::from_str(BASE).unwrap()
}
fn compare(a: &Value, b: &Value, flags: &[&str], code: i32) -> Value {
    let d = tempdir().unwrap();
    put(d.path(), "a", &a.to_string());
    put(d.path(), "b", &b.to_string());
    let r = json(cli(d.path()).args(["diff", "a", "b"]).args(flags), code);
    assert_eq!(r["kind"], "envora.diff");
    let rows = r["differences"].as_array().unwrap();
    let counts = &r["summary"];
    for (severity, key) in [
        ("blocker", "blockers"),
        ("warning", "warnings"),
        ("informational", "informational"),
        ("incomparable", "incomparable"),
    ] {
        assert_eq!(
            rows.iter()
                .filter(|row| row["severity"] == severity)
                .count(),
            counts[key].as_u64().unwrap() as usize
        );
    }
    assert_eq!(
        rows.len() as u64,
        counts["differences"].as_u64().unwrap() + counts["incomparable"].as_u64().unwrap()
    );
    r
}
#[test]
fn round_trip_and_canonical_order() {
    let d = tempdir().unwrap();
    put(d.path(), "a", BASE);
    let s = Snapshot::read(&d.path().join("a")).unwrap();
    let encoded = s.encode().unwrap();
    put(d.path(), "b", &encoded);
    assert_eq!(Snapshot::read(&d.path().join("b")).unwrap(), s);
    let mut b = baseline();
    b["scopes"][0]["checks"].as_array_mut().unwrap().reverse();
    b["scopes"][0]["stacks"].as_array_mut().unwrap().reverse();
    put(d.path(), "b", &b.to_string());
    assert_eq!(
        Snapshot::read(&d.path().join("b"))
            .unwrap()
            .encode()
            .unwrap(),
        encoded
    );
    assert_eq!(
        compare(&baseline(), &b, &["--strict"], 0)["summary"]["differences"],
        0
    );
}

#[test]
fn compatible_patch_versions_are_information() {
    let mut b = baseline();
    b["scopes"][0]["checks"][0]["version"] = json!("22.15.0");
    let v = compare(&baseline(), &b, &[], 0);
    assert_eq!(v["summary"]["informational"], 1);
    assert!(
        v["differences"][0]["reason"]
            .as_str()
            .unwrap()
            .contains("Both versions")
    );
    compare(&baseline(), &b, &["--strict"], 1);
}
#[test]
fn incompatible_version_direction_and_filters() {
    let b = serde_json::from_str(include_str!("../examples/comparison/broken.json")).unwrap();
    let v = compare(&baseline(), &b, &["--only", "runtimes"], 1);
    assert_eq!(v["summary"]["blockers"], 1);
    let row = &v["differences"][0];
    assert_eq!(row["baseline_check"]["version"], "22.14.0");
    assert_eq!(row["target_check"]["version"], "18.20.4");
    assert_eq!(
        compare(&b, &baseline(), &[], 0)["summary"]["informational"],
        2
    );
}
#[test]
fn missing_and_restored_tools() {
    for index in [0, 1] {
        let mut b = baseline();
        let fact = &mut b["scopes"][0]["checks"][index];
        fact.as_object_mut().unwrap().remove("version");
        fact["state"] = json!("missing");
        assert_eq!(compare(&baseline(), &b, &[], 1)["summary"]["blockers"], 1);
        assert_eq!(
            compare(&b, &baseline(), &[], 0)["summary"]["informational"],
            1
        );
    }
}
#[test]
fn service_dependency_and_port_regressions() {
    let mut b = baseline();
    for (i, state) in [(2, "missing"), (5, "refused"), (6, "reachable")] {
        b["scopes"][0]["checks"][i]["state"] = json!(state)
    }
    let v = compare(&baseline(), &b, &[], 1);
    assert_eq!(v["summary"]["warnings"], 2);
    assert_eq!(v["summary"]["blockers"], 1);
    assert_eq!(v["differences"][0]["category"], "services");
}
#[test]
fn required_daemon_unavailable() {
    let mut a = baseline();
    a["scopes"][0]["checks"]
        .as_array_mut()
        .unwrap()
        .push(json!({"category":"docker","name":"daemon","state":"reachable","policy":"required"}));
    let mut b = a.clone();
    b["scopes"][0]["checks"][7]["state"] = json!("unavailable");
    assert_eq!(compare(&a, &b, &[], 1)["summary"]["blockers"], 1);
}
#[test]
fn empty_and_missing_variables_use_policy() {
    for state in ["empty", "missing"] {
        let mut b = baseline();
        for index in [3, 4] {
            b["scopes"][0]["checks"][index]["state"] = json!(state)
        }
        let v = compare(&baseline(), &b, &[], 1);
        assert_eq!(v["summary"]["blockers"], 1);
        assert_eq!(v["summary"]["informational"], 1);
        assert_eq!(v["differences"][0]["name"], "DATABASE_URL");
    }
}
#[test]
fn unknown_and_disabled_are_incomparable() {
    let mut b = baseline();
    let c = &mut b["scopes"][0]["checks"];
    c[0].as_object_mut().unwrap().remove("version");
    c[0]["state"] = json!("unknown");
    c[5]["state"] = json!("disabled");
    let v = compare(&baseline(), &b, &[], 0);
    assert_eq!(v["summary"]["incomparable"], 2);
    assert_eq!(v["summary"]["differences"], 0);
    compare(&baseline(), &b, &["--strict"], 1);
}
#[test]
fn platform_differences_do_not_block() {
    let mut b = baseline();
    b["platform"] = json!({"os":"windows","architecture":"aarch64"});
    assert_eq!(
        compare(&baseline(), &b, &[], 0)["summary"]["informational"],
        2
    );
}
#[test]
fn different_requirements_and_stacks() {
    let mut b = baseline();
    b["scopes"][0]["checks"][0]["requirements"] = json!([">=24"]);
    assert_eq!(compare(&baseline(), &b, &[], 0)["summary"]["warnings"], 1);
    b["scopes"][0]["stacks"] = json!(["node", "python"]);
    b["scopes"][0]["checks"][3]["state"] = json!("missing");
    assert_eq!(compare(&baseline(), &b, &[], 0)["summary"]["blockers"], 0);
}
#[test]
fn deterministic_live_and_offline_modes() {
    let d = tempdir().unwrap();
    put(
        d.path(),
        ".envora.toml",
        "[environment]\nrequired=['ED_SNAP_DB']",
    );
    let mut cmd = cli(d.path());
    cmd.arg("snapshot").env("ED_SNAP_DB", SECRET);
    let out = run(&mut cmd, 0);
    assert_eq!(out, run(cmd.arg("--json"), 0));
    assert!(!out.contains(SECRET));
    assert!(!d.path().join("working.json").exists());
    put(d.path(), "working.json", &out);
    let v = json(
        cli(d.path())
            .args(["diff", "working.json"])
            .env_remove("ED_SNAP_DB"),
        1,
    );
    assert_eq!(v["summary"]["blockers"], 1);
    run(
        cli(d.path()).args(["snapshot", "--output", "working.json"]),
        3,
    );
    assert_eq!(
        fs::read_to_string(d.path().join("working.json")).unwrap(),
        out
    );
}
#[test]
fn nested_members_are_matched_by_id() {
    let d = tempdir().unwrap();
    for name in ["web app", "внутренний"] {
        put(d.path(), &format!("{name}/.env.example"), "ED_MEMBER=\n")
    }
    let a = json(cli(d.path()).args(["snapshot", ".", "--recursive"]), 0);
    assert_eq!(a["scopes"].as_array().unwrap().len(), 3);
    assert!(!a.to_string().contains("внутренний"));
    let mut b = a.clone();
    b["scopes"].as_array_mut().unwrap().reverse();
    compare(&a, &b, &["--strict"], 0);
    put(d.path(), "web app/.env", "ED_MEMBER=synthetic");
    let b = json(cli(d.path()).args(["snapshot", ".", "--recursive"]), 0);
    assert_eq!(compare(&a, &b, &[], 0)["summary"]["differences"], 1);
}
#[test]
fn privacy_and_unique_secrets_across_all_outputs() {
    let d = tempdir().unwrap();
    put(
        d.path(),
        "package.json",
        &format!(r#"{{"name":"{SECRET}","scripts":{{"test":"{SECRET}"}}}}"#),
    );
    put(
        d.path(),
        ".envora.toml",
        &format!(
            "[project]\nname='{SECRET}'\n[environment]\nrequired=['ED_SNAP_PRIVATE']\n[[services]]\nname='{SECRET}'\nport=45001\n"
        ),
    );
    put(
        d.path(),
        ".env",
        &format!("ED_SNAP_PRIVATE='https://a:{SECRET}@example.invalid'\n"),
    );
    put(
        d.path(),
        "compose.yaml",
        &format!("services:\n  app:\n    environment: [\"K=${{ED_MISSING:?{SECRET}}}\"]"),
    );
    let normal = run(
        cli(d.path()).args(["snapshot", "--no-exec", "--no-network", "--verbose"]),
        0,
    );
    let private = run(
        cli(d.path()).args(["snapshot", "--private", "--no-exec"]),
        0,
    );
    for text in [&normal, &private] {
        assert!(
            !text.contains(SECRET)
                && !text.contains("https://")
                && !text.contains(&*d.path().to_string_lossy())
        )
    }
    assert!(normal.contains("ED_SNAP_PRIVATE"));
    for label in ["ED_SNAP_PRIVATE", "ED_MISSING", "45001", "platform"] {
        assert!(!private.contains(label))
    }
    put(d.path(), "a", &normal);
    put(d.path(), ".env", "ED_SNAP_PRIVATE=");
    run(
        cli(d.path()).args(["snapshot", "--output", "b", "--no-network", "--no-exec"]),
        0,
    );
    for format in ["json", "terminal", "markdown"] {
        let result = cli(d.path())
            .args(["diff", "a", "b", "--verbose", "--format", format])
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(1));
        for stream in [&result.stdout, &result.stderr] {
            assert!(!String::from_utf8_lossy(stream).contains(SECRET))
        }
    }
    let err = cli(d.path())
        .args(["diff", SECRET, "--json"])
        .output()
        .unwrap();
    assert_eq!(err.status.code(), Some(3));
    assert!(!String::from_utf8_lossy(&err.stdout).contains(SECRET) && err.stderr.is_empty());
}
#[test]
fn strict_snapshot_validation_and_safe_errors() {
    let d = tempdir().unwrap();
    put(d.path(), "base", BASE);
    let mut cases = vec![
        String::new(),
        "{}".into(),
        format!("{{{SECRET}"),
        "x".repeat(4 * 1024 * 1024 + 1),
    ];
    for (path, value) in [
        ("/schema_version", json!(2)),
        ("/kind", json!("envora.diff")),
        ("/private", json!(1)),
        ("/scopes/0/checks/0/name", json!("node\u{1b}[31m")),
        ("/scopes/0/checks/3/name", json!("[label](malicious)")),
        ("/scopes/0/checks/0/requirements", json!([SECRET])),
        ("/platform/os", json!(SECRET)),
    ] {
        let mut b = baseline();
        *b.pointer_mut(path).unwrap() = value;
        cases.push(b.to_string());
    }
    for path in ["/scopes", "/scopes/0/checks"] {
        let mut b = baseline();
        let a = b.pointer_mut(path).unwrap().as_array_mut().unwrap();
        a.push(a[0].clone());
        cases.push(b.to_string());
    }
    for raw in cases {
        put(d.path(), "invalid", &raw);
        let result = cli(d.path())
            .args(["diff", "base", "invalid", "--json"])
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2));
        let out = String::from_utf8(result.stdout).unwrap();
        assert!(!out.contains(SECRET) && !out.contains("malicious") && result.stderr.is_empty());
        assert_eq!(serde_json::from_str::<Value>(&out).unwrap()["exit_code"], 2);
    }
}
#[test]
fn saved_comparison_never_needs_local_scan() {
    let d = tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    put(
        d.path(),
        ".envora.toml",
        &format!(
            "[[services]]\nname='app'\nport={}\n",
            listener.local_addr().unwrap().port()
        ),
    );
    put(d.path(), "package.json", "{}");
    put(d.path(), "snapshot", BASE);
    let mut command = cli(d.path());
    command
        .args(["diff", "snapshot", "snapshot"])
        .env("PATH", "");
    assert!(run(&mut command, 0).contains("No environment differences"));
    assert!(listener.accept().is_err());
    put(d.path(), ".envora.toml", "not valid TOML");
    assert!(run(&mut command, 0).contains("No environment differences"));
}
#[test]
fn plain_and_markdown_output() {
    let path = Path::new("examples/comparison");
    let mut cmd = cli(path);
    cmd.args([
        "diff",
        "working.json",
        "broken.json",
        "--ascii",
        "--no-color",
    ]);
    let text = run(&mut cmd, 1);
    assert!(text.contains("- 22.14.0") && text.contains("+ 18.20.4") && !text.contains('\x1b'));
    let md = run(cmd.args(["--format", "markdown"]), 1);
    assert!(md.starts_with("# Envora") && md.contains("DATABASE_URL") && !md.contains('\x1b'));
}
#[test]
fn snapshot_no_overwrite_symlink_or_existing() {
    let d = tempdir().unwrap();
    put(d.path(), "package.json", "{}");
    put(d.path(), "old", SECRET);
    run(
        cli(d.path()).args(["snapshot", "--no-exec", "--output", "old"]),
        3,
    );
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(d.path().join("old"), d.path().join("link")).unwrap();
        run(
            cli(d.path()).args(["snapshot", "--no-exec", "--output", "link"]),
            3,
        );
        run(cli(d.path()).args(["diff", "link", "link"]), 2);
    }
    assert_eq!(fs::read_to_string(d.path().join("old")).unwrap(), SECRET);
}

#[test]
fn required_variable_loss_is_not_a_new_project() {
    let d = tempdir().unwrap();
    put(
        d.path(),
        ".envora.toml",
        "[environment]\nrequired=['ED_SNAP_DB']",
    );
    put(d.path(), ".env", "ED_SNAP_DB=test");
    let a = json(cli(d.path()).arg("snapshot"), 0);
    fs::remove_file(d.path().join(".env")).unwrap();
    assert!(has(&json(cli(d.path()).arg("env"), 1), "ED021", "fail"));
    let b = json(cli(d.path()).arg("snapshot"), 0);
    assert_eq!(compare(&a, &b, &[], 1)["summary"]["blockers"], 1);
}
