"""Exercise the local Docker CLI and daemon on a clean Linux CI runner."""
import json
from pathlib import Path
import subprocess
import tempfile

exe = Path(__file__).resolve().parents[1] / "target/debug/envora"


def require(root, expected, *args):
    report = json.loads(subprocess.check_output([exe, "check", ".", "--json", *args],
                                                cwd=root, timeout=15))
    observed = {(row["code"], row["status"]) for row in report["diagnostics"]}
    if not expected <= observed:
        raise RuntimeError(f"Missing Docker observations {expected - observed}, saw {observed}")


with tempfile.TemporaryDirectory() as folder:
    root = Path(folder)
    (root / "compose.yaml").write_text("services:\n  db:\n    image: postgres:17\n", encoding="utf-8")
    healthy = {("ED000", "pass"), ("ED031", "pass"), ("ED032", "info")}
    require(root, healthy)
    (root / ".envora.toml").write_text("docker_required = true\n", encoding="utf-8")
    require(root, healthy)
    require(root, {("ED000", "pass"), ("ED031", "skip")}, "--no-network")
    require(root, {("ED000", "skip")}, "--no-exec")
    print("Docker CLI, daemon ping, Compose plugin and disabled probes verified.")
