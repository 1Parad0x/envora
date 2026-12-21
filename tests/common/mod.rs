use serde_json::Value;
use std::{fs, path::Path, process::Command};
pub fn cli(dir: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_envora"));
    c.current_dir(dir)
        .env_remove("VIRTUAL_ENV")
        .env_remove("ORBIT_DATABASE_URL")
        .env_remove("ORBIT_PASSWORD")
        .env_remove("ORBIT_PORT");
    c
}
pub fn run(c: &mut Command, code: i32) -> String {
    let out = c.output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}
pub fn json(c: &mut Command, code: i32) -> Value {
    let out = run(c.arg("--json"), code);
    assert!(!out.contains('\x1b'));
    let value: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value["schema_version"], 1);
    if let Some(items) = value["diagnostics"].as_array() {
        for (status, field) in [
            ("pass", "passed"),
            ("warn", "warnings"),
            ("fail", "errors"),
            ("skip", "skipped"),
            ("info", "info"),
            ("unknown", "unknown"),
        ] {
            assert_eq!(
                items.iter().filter(|d| d["status"] == status).count(),
                value["summary"][field].as_u64().unwrap() as usize
            );
        }
        for item in items {
            assert!(envora::model::explanation(item["code"].as_str().unwrap()).is_some())
        }
    }
    value
}
pub fn put(dir: &Path, file: &str, content: &str) {
    let target = dir.join(file);
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(target, content).unwrap();
}
pub fn has(v: &Value, code: &str, status: &str) -> bool {
    v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["code"] == code && d["status"] == status)
}
