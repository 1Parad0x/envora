"""Build and smoke-test a native, unpublished Envora archive. Python 3.12+."""
import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
DIST = ROOT / "dist"


def output(*args):
    return subprocess.check_output(args, cwd=ROOT, text=True, encoding="utf-8", timeout=120)


def notices(packages, destination, target):
    with destination.open("w", encoding="utf-8") as file:
        libraries = ["rust"] + (["musl", "libunwind"] if target.endswith("-musl") else [])
        for name in libraries:
            print(name, (ROOT / "scripts/licenses" / f"{name}.txt").read_text(encoding="utf-8"),
                  sep="\n", file=file)
        for package in sorted(packages, key=lambda p: p["id"]):
            if not package["source"]:
                continue
            root = Path(package["manifest_path"]).parent
            print(package["name"], package["version"], package["license"], file=file)
            files = [p for p in root.iterdir() if p.name.lower().startswith(
                ("license", "copying", "copyright", "notice")) and p.is_file()]
            files.extend((root / ".licenses").glob("*"))
            if not files:
                raise RuntimeError(f"Review license for {package['name']}")
            for path in sorted(files):
                print(path.name, path.read_text(encoding="utf-8"), sep="\n", file=file)


def digest(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def build(stage, target, binary):
    host = next(line.split()[1] for line in output("rustc", "-vV").splitlines()
                if line.startswith("host:"))
    if target != host and (host, target) != ("x86_64-unknown-linux-gnu", "x86_64-unknown-linux-musl"):
        raise ValueError(f"Unexpected native target {target} on {host}")
    # Rust panic locations can embed local build paths even in stripped binaries.
    env = os.environ.copy()
    flags = env.get("CARGO_ENCODED_RUSTFLAGS")
    if flags is None:
        flags = "\x1f".join(env.get("RUSTFLAGS", "").split())
    prefixes = [Path.home(), Path(env.get("CARGO_HOME", Path.home() / ".cargo")).resolve(), ROOT]
    remap = [f"--remap-path-prefix={path}=source" for path in prefixes]
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(filter(None, [flags, *remap]))
    subprocess.run(["cargo", "build", "--release", "--locked", "--target", target],
                   check=True, cwd=ROOT, env=env)
    metadata = json.loads(output("cargo", "metadata", "--locked", "--format-version",
                                 "1", "--filter-platform", target))
    stage.mkdir(exist_ok=True, parents=True)
    for name in ("INSTALL.md", "LICENSE"):
        shutil.copyfile(ROOT / name, stage / name)
    shutil.copyfile(Path(metadata["target_directory"]) / target / "release" / binary,
                    stage / binary)
    notices(metadata["packages"], stage / "THIRD-PARTY.txt", target)
    for file in stage.iterdir():
        data = file.read_bytes()
        if any(os.fsencode(path) in data for path in prefixes if path.parent != path):
            raise RuntimeError(f"Local build path in {file.name}")


def pack(stage, archive, expected, binary):
    if {p.name for p in stage.iterdir()} != expected or any(
            p.is_symlink() or not p.is_file() for p in stage.iterdir()):
        raise RuntimeError("Unexpected distribution files")
    if archive.suffix == ".zip":
        with zipfile.ZipFile(archive, "w") as dest:
            for name in sorted(expected):
                dest.writestr(zipfile.ZipInfo(name), (stage / name).read_bytes(),
                              compress_type=zipfile.ZIP_DEFLATED)
    else:
        with archive.open("wb") as file, gzip.GzipFile(
                filename="", mode="wb", fileobj=file, mtime=0) as compressed, tarfile.open(
                    fileobj=compressed, mode="w") as dest:
            for name in sorted(expected):
                info = tarfile.TarInfo(name)
                info.mode = 0o755 if name == binary else 0o644
                info.size = (stage / name).stat().st_size
                with (stage / name).open("rb") as data:
                    dest.addfile(info, data)


def verify(archive, expected, binary, version):
    with tempfile.TemporaryDirectory() as temp:
        directory = Path(temp)
        if archive.suffix == ".zip":
            with zipfile.ZipFile(archive) as source:
                if sorted(source.namelist()) != sorted(expected):
                    raise RuntimeError("Unexpected ZIP contents")
                source.extractall(directory)
        else:
            with tarfile.open(archive) as source:
                if sorted(source.getnames()) != sorted(expected) or any(
                        not f.isfile() or f.uid or f.gid or f.uname or f.gname for f in source):
                    raise RuntimeError("Unexpected tar contents or ownership")
                source.extractall(directory, filter="data")
        exe = directory / binary
        if not os.access(exe, os.X_OK):
            raise RuntimeError("Missing executable permission")
        if output(exe, "--version").strip() != f"envora {version}":
            raise RuntimeError("Version mismatch")
        output(exe, "--help")
        # Run outside the checkout with a local, deterministic project.
        project = directory / "Žilina тест project"
        project.mkdir()
        (project / ".envora.toml").write_bytes(b'[environment]\r\noptional=["ENVORA_TEST"]\r\n')
        (project / ".env.example").write_bytes(b"ENVORA_TEST=\r\n")
        for args in [[], ["check"], ["--json"], ["snapshot", "--output", "working.json"],
                     ["diff", "working.json", "--strict", "--json"]]:
            result = subprocess.check_output([exe, *args], cwd=project, timeout=15)
            if "--json" in args and json.loads(result)["schema_version"] != 1:
                raise RuntimeError("Invalid JSON report")
        snapshot = json.loads(output(exe, "snapshot", "examples/orbit", "--no-exec", "--private"))
        if snapshot["kind"] != "envora.snapshot" or "platform" in snapshot:
            raise RuntimeError("Unexpected private snapshot")
        report = json.loads(output(exe, "check", "examples/orbit", "--no-exec", "--no-network", "--json"))
        if report["project"]["name"] != "orbit":
            raise RuntimeError("Unexpected sample report")
        sample = subprocess.run([exe, "diff", "examples/comparison/working.json",
                                 "examples/comparison/broken.json", "--json"],
                                cwd=ROOT, capture_output=True, timeout=15)
        if sample.returncode != 1 or json.loads(sample.stdout)["summary"]["blockers"] != 2:
            raise RuntimeError("Unexpected comparison")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target")
    parser.add_argument("--step", choices=["all", "build", "pack", "verify"], default="all")
    args = parser.parse_args()
    target = args.target or next(line.split()[1] for line in output("rustc", "-vV").splitlines()
                                if line.startswith("host:"))
    if not target.isascii() or not target.replace("-", "").replace("_", "").isalnum():
        parser.error("Invalid target triple")
    version = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    binary, suffix = ("envora.exe", "zip") if "windows" in target else ("envora", "tar.gz")
    expected = {binary, "INSTALL.md", "LICENSE", "THIRD-PARTY.txt"}
    DIST.mkdir(exist_ok=True)
    archive = DIST / f"envora-v{version}-{target}.{suffix}"
    stage = ROOT / "target" / "distribution" / target
    if args.step in ("all", "build"):
        build(stage, target, binary)
        if args.step == "build":
            return
    sums = DIST / "SHA256SUMS"
    if args.step in ("all", "pack"):
        with tempfile.TemporaryDirectory(dir=DIST) as temp:
            path = Path(temp) / archive.name
            pack(stage, path, expected, binary)
            if args.step == "all":
                verify(path, expected, binary, version)
            path.replace(archive)
        # Preserve only previously recorded, still valid checksums from this version.
        entries = {}
        if sums.exists():
            for line in sums.read_text(encoding="ascii").splitlines():
                value, name = line.split("  ", 1)
                if (Path(name).name == name and name.startswith(f"envora-v{version}-")
                        and (DIST / name).is_file() and digest(DIST / name) == value):
                    entries[name] = value
        entries[archive.name] = digest(archive)
        sums.write_text("".join(f"{entries[k]}  {k}\n" for k in sorted(entries)),
                        encoding="ascii", newline="\n")
        if args.step == "pack":
            return
    if f"{digest(archive)}  {archive.name}" not in sums.read_text(encoding="ascii").splitlines():
        raise RuntimeError("Checksum mismatch")
    if args.step == "verify":
        verify(archive, expected, binary, version)
    print(f"Verified {archive.name}  {digest(archive)}")


if __name__ == "__main__":
    main()
