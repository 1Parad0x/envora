# Envora

**Works on my machine? Find out why.**

Envora checks the tools, versions, settings and local services a project expects. When the same code runs for a teammate, compare your environments to find out what changed.

Run `envora` in a checkout, or try `envora --no-exec --no-network` for a static check.

![A real Orbit scan finds incompatible Node.js, missing dependency markers and an unset variable. Python satisfies the project requirement.](docs/assets/demo.svg)

## Install

To build from source with stable Rust and Cargo on PATH, run

```sh
git clone https://github.com/1Parad0x/envora.git
cd envora
cargo install --path . --locked
envora --version
```

Add Cargo's bin directory to PATH if needed. The default is `$HOME/.cargo/bin` on Linux and macOS or `%USERPROFILE%\.cargo\bin` on Windows. This project is not distributed through crates.io.

For prebuilt binaries, check the [release list](https://github.com/1Parad0x/envora/releases) for your OS and CPU. Verify the archive against the matching `SHA256SUMS` before extracting it. [Installation and checksum instructions](INSTALL.md)

## First check

```sh
envora
envora check examples/orbit
envora explain ED002
```

Orbit is a synthetic mixed project with an older Node.js requirement. Its results depend on your machine. The screenshot above captures an actual Linux run from that directory.

## Compare two development environments

In the working checkout, capture a baseline and review the JSON before sharing it.

```sh
envora snapshot --output working.json
```

In the other checkout, run the comparison. The first file is always the baseline.

```sh
envora diff working.json
envora diff working.json --only runtimes
```

Try an entirely offline comparison of the two synthetic files in this repository.

```sh
envora diff examples/comparison/working.json examples/comparison/broken.json
```

![Actual comparison output shows Node.js falling from 22.14.0 to 18.20.4 under a minimum of 22, and a missing required DATABASE_URL.](docs/assets/environment-diff.svg)

Both changes in this example are potential blockers. A patch update satisfying the original range is informational. A disabled check is incomparable. Equal snapshots can still share problems, so use `check` to validate readiness.

Snapshots include selected tool versions, requirements, installation hints, variable **names and states**, platform and local endpoint observations. Only the presence and empty state of a setting are needed for comparison. Its value stays local. Snapshots omit project names, paths, command lines and timestamps. `envora snapshot --private` keeps root tool and dependency information and omits the platform, variables and TCP endpoints. Always review metadata before sharing. [Snapshot format and comparison rules](docs/snapshots.md)

## Useful commands

| Command | Purpose |
| --- | --- |
| `envora detect --recursive` | Find nested projects without probing tools |
| `envora --no-exec --no-network` | Inspect an unfamiliar checkout without child processes or socket probes |
| `envora env` | Check required, empty and optional variables |
| `envora ports` | Check declared loopback endpoints |
| `envora port 3000` | Observe a single local TCP port |
| `envora --only node,python` | Focus on selected ecosystems |
| `envora --format markdown --output report.md` | Export a new report |
| `envora completions fish` | Generate shell completions |

Use `--verbose` for explanations, `--quiet` for a compact problem report and `--ascii --no-color` for plain status labels. Output files must be new.

## Coverage

| Ecosystem | What Envora can establish |
| --- | --- |
| Node.js | npm ranges, version declarations and conflicts, manager hints for npm, pnpm, Yarn and Bun, lockfiles, PnP and installation markers |
| Python | PEP 440 project specifiers, version files, system interpreter and virtual environment hints, Poetry, Pipenv and uv markers |
| Rust | Cargo package and workspace metadata, numeric minimums, inherited minimums in recursive scans, exact pins, rustc, Cargo and rustup |
| Environment | Templates, process and local files, empty values, duplicates, explicit required and optional keys |
| Docker and Compose | CLI, default Unix daemon socket, system plugin files, static service declarations, simple references, substitutions and published TCP ports |
| Local services | IPv4 and IPv6 loopback reachability, free-port expectations, same-user listener attribution where available on Linux |
| Go, Java, PHP, Ruby | Project markers only |

## Optional configuration

Preview with `envora init --dry-run` and create with `envora init`. A template key is a hint. Mark real requirements explicitly in `.envora.toml`.

```toml
[environment]
required = ["DATABASE_URL"]
optional = ["SENTRY_DSN"]

[[services]]
name = "PostgreSQL"
port = 5432
required = true
```

[Configuration, precedence and limits](docs/configuration.md)

## CI

```sh
envora check . --strict --no-network --json
envora diff working.json --strict --json
```

| Exit | Check | Diff |
| --- | --- | --- |
| 0 | Policy satisfied | No blocking changes |
| 1 | Unmet requirement | Potential blocker |
| 2 | Invalid arguments or configuration | Invalid arguments, configuration or snapshot |
| 3 | No project or operational error | Input unavailable or comparison prevented |

Strict checks also fail on warnings and unknowns. Strict comparisons fail on **any** difference or incomparable check. A successful snapshot creation returns 0 even if the project has failures. [Diagnostic codes and JSON contract](docs/diagnostics.md)

## Privacy and limitations

Envora never runs project scripts, installs dependencies or sources environment files. A normal scan trusts external tools on PATH and may connect to loopback or the default Docker socket. Ordinary reports include labels and relative paths. Review them before sharing. [Security and trust boundaries](SECURITY.md)

- Workspace and package markers cannot prove a complete installation. A system interpreter may differ from the active virtual environment.
- Moving aliases, custom shims and unsupported syntax can produce unknown results. Compose files are analyzed separately. Profiles and dynamic port overrides can prevent a probe.
- TCP acceptance establishes reachability only. Envora does not authenticate or test application health.
- CI targets Linux x86-64 and ARM64, Windows x64, and both Intel and Apple Silicon Macs. Check the release notes for verified downloads. GNU Linux builds depend on the build host’s glibc. The x86-64 musl archive is statically linked.

## Development

```sh
cargo build --locked
cargo test --locked
cargo run -- check .
```

[Contributing and packaging](CONTRIBUTING.md) · [Changelog](CHANGELOG.md) · [MIT license](LICENSE)
