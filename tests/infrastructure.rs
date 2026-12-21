mod common;
use common::*;
use std::{net::TcpListener, path::Path};
use tempfile::tempdir;

#[test]
fn compose_mappings_and_profiles() {
    let v = json(
        cli(Path::new("tests/fixtures/compose")).args(["--no-network", "--no-exec"]),
        1,
    );
    let text = v.to_string();
    for host in ["db 5432", "web 3000", "web 8080", "web 8081"] {
        assert!(text.contains(host))
    }
    assert!(!text.contains("6379") && !text.contains("supply a value"));
    assert!(has(&v, "ED034", "warn") && has(&v, "ED021", "fail"));
    assert_eq!(v["summary"]["skipped"], 5);
}
#[test]
fn compose_env_operators() {
    let d = tempdir().unwrap();
    put(d.path(), ".env", "ED_A=\nED_B=");
    put(
        d.path(),
        "docker-compose.yml",
        r#"services:
  app:
    environment: ["A=${ED_A?required}", "B=${ED_B:?nonempty}", "C=${ED_C-def}", "D=${ED_D:-def}", "E=${ED_E}", "F=$${ED_IGNORE}"]
"#,
    );
    let v = json(cli(d.path()).arg("env"), 1);
    assert!(has(&v, "ED022", "fail") && has(&v, "ED024", "pass") && has(&v, "ED021", "warn"));
    assert_eq!(v["diagnostics"].as_array().unwrap().len(), 3);
}
#[test]
fn invalid_yaml_and_missing_docker() {
    let d = tempdir().unwrap();
    put(d.path(), "compose.yml", "services: [oops");
    let v = json(cli(d.path()).env("PATH", "").arg("--no-network"), 0);
    assert!(has(&v, "ED030", "warn") && has(&v, "ED050", "warn"));
    assert!(!has(&v, "ED031", "warn"));
}
#[test]
fn dynamic_port_values_never_become_targets() {
    let d = tempdir().unwrap();
    put(
        d.path(),
        "docker-compose.yaml",
        r#"services:
  web:
    image: nginx
    ports: ["${ED_WEB_PORT:-8000}:80", "9000", "8001-8009:80", "192.0.2.1:8081:80", "9001:53/udp"]
"#,
    );
    let v = json(cli(d.path()).arg("ports").env("ED_WEB_PORT", "49001"), 0);
    assert!(!v.to_string().contains("49001") && !v.to_string().contains("8000"));
    assert!(has(&v, "ED033", "skip") && !has(&v, "ED042", "info"));
}
#[cfg(unix)]
#[test]
fn custom_docker_endpoint_is_never_contacted() {
    use std::os::unix::fs::symlink;
    let d = tempdir().unwrap();
    put(d.path(), "app/Dockerfile", "FROM scratch");
    symlink("/bin/echo", d.path().join("docker")).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let v = json(
        cli(&d.path().join("app")).env("PATH", d.path()).env(
            "DOCKER_HOST",
            format!("tcp://{}", listener.local_addr().unwrap()),
        ),
        0,
    );
    assert!(has(&v, "ED031", "skip") && listener.accept().is_err());
}
#[test]
fn occupied_port_and_required_service() {
    let d = tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    put(
        d.path(),
        ".envora.toml",
        &format!("[[ports]]\nport={port}\nexpect='free'"),
    );
    let v = json(cli(d.path()).arg("ports"), 0);
    assert!(has(&v, "ED040", "warn"));
    put(
        d.path(),
        ".envora.toml",
        &format!("[[services]]\nname='redis'\nport={port}\nrequired=true"),
    );
    let v = json(cli(d.path()).arg("ports"), 0);
    assert!(has(&v, "ED042", "pass") && v.to_string().contains("Health unverified"));
    let explicit = json(cli(d.path()).args(["port", &port.to_string()]), 0);
    assert!(explicit.to_string().contains("IPv4 Accepted"));
}
#[test]
fn ipv6_listener() {
    let Ok(listener) = TcpListener::bind("[::1]:0") else {
        return;
    };
    let port = listener.local_addr().unwrap().port().to_string();
    let v = json(cli(Path::new(".")).args(["port", &port]), 0);
    assert!(v.to_string().contains("IPv6 Accepted"));
}
#[test]
fn free_then_missing_service() {
    let d = tempdir().unwrap();
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    if TcpListener::bind(("::1", port)).is_err() {
        return;
    }
    put(
        d.path(),
        ".envora.toml",
        &format!("[[ports]]\nport={port}\nexpect='free'"),
    );
    assert!(has(&json(cli(d.path()).arg("ports"), 0), "ED042", "pass"));
    put(
        d.path(),
        ".envora.toml",
        &format!("[[services]]\nport={port}\nname='db'\nrequired=true"),
    );
    assert!(has(&json(cli(d.path()).arg("ports"), 1), "ED041", "fail"));
}
#[test]
fn no_network_produces_no_handshake() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let v = json(cli(Path::new(".")).args(["port", &port, "--no-network"]), 0);
    assert!(has(&v, "ED042", "skip") && listener.accept().is_err());
}

#[test]
fn explicit_ipv4_mapping_ignores_ipv6_listener() {
    let Ok(listener) = TcpListener::bind("[::1]:0") else {
        return;
    };
    let port = listener.local_addr().unwrap().port();
    if TcpListener::bind(("127.0.0.1", port)).is_err() {
        return;
    }
    let d = tempdir().unwrap();
    put(
        d.path(),
        "compose.yaml",
        &format!("services:\n  db:\n    image: postgres:17\n    ports: ['127.0.0.1:{port}:5432']"),
    );
    let v = json(cli(d.path()).arg("ports"), 0);
    assert!(has(&v, "ED041", "warn") && v.to_string().contains("IPv6 Unchecked"));
    listener.set_nonblocking(true).unwrap();
    assert!(listener.accept().is_err());
}
#[test]
fn required_docker_and_conflicting_policy() {
    let d = tempdir().unwrap();
    put(d.path(), ".envora.toml", "docker_required=true");
    assert!(has(
        &json(cli(d.path()).env("PATH", ""), 1),
        "ED030",
        "fail"
    ));
    put(
        d.path(),
        ".envora.toml",
        "docker_required=true\n[checks]\ndocker=false",
    );
    json(&mut cli(d.path()), 2);
}
