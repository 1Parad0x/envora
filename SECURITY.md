# Security and privacy

For a first look at an unfamiliar checkout, use `envora detect .` or `envora check . --no-exec --no-network`. A regular scan reads project data, probes selected installed tools and may open local connections. It never requests package installation, evaluates scripts, sources dotenv files, runs a project build or contacts an update service. There is no telemetry.

## Trust boundaries

- Trust the Envora executable, operating system, tool installations and absolute PATH directories outside the project. Native executable headers, canonical paths and a cleared child environment reduce risk. They cannot authenticate a tool. An arbitrary native executable or version-manager shim installed outside the protected checkout can behave maliciously. Use both disabling flags if that boundary is uncertain.
- Version probes have fixed arguments, null stdin and stderr, a neutral working directory and capped stdout. Python uses isolation and skips site initialization. Rustup proxies run away from local overrides with auto-install disabled. The version may differ from the one selected by a shell, virtual environment or project override. Package-manager wrappers are not launched.
- Input files must be regular files. Recursive discovery skips directory links, common build folders and nested Git repositories. Unix input opens also refuse final-component symlinks and use nonblocking mode. The user selects the root and any explicit config or output path. Do not rely on these checks as a sandbox against concurrent filesystem changes, hard links, mounted filesystems or malicious host configuration.
- Local TCP connections send no payload. A Docker availability check on Unix may send a fixed HTTP ping to the conventional local socket. A custom Docker endpoint from the environment disables the ping. Saved Docker contexts, private credentials and user Docker configuration are never loaded by Envora to choose a target. Use `--no-network` to disable these checks.
- Dotenv and process values are reduced to presence and empty state. Compose messages, command bodies, parser excerpts and raw probe output do not enter a report. Variable names, project labels, service names, paths relative to the project and public version declarations are visible. Never put secrets in these fields. Review reports before sharing. A project can infer presence of a named variable from the report. Avoid sharing unreviewed output from privileged CI jobs.
- Only `init` and explicit report or snapshot export write project files. Both require a new destination. Installation suggestions may run third-party code if you execute them. Review a project first.

## Limits

Project inputs are limited to 512 KiB per file, snapshots to 4 MiB, configurations to 64 KiB, dotenv parsing to 512 keys per file and configured value files to eight. Compose parsing limits depth, events and aliases. The scanner inspects up to 64 services per document, 32 mappings per service and 256 substitution names per document. Recursive discovery visits at most 10,000 directory entries and defaults to five levels and 64 nested projects. The CLI allows up to 12 levels and 128 nested projects.

Each tool is probed once per invocation with a default two-second deadline (1–15 seconds) and 4 KiB of stdout. Timeout handling kills and reaps the direct child. It does not manage process trees. TCP probes allow up to three seconds per address on Windows and 120 ms elsewhere, with a maximum of 32 distinct ports per run. Windows may retry closed ports. Use `--no-network` for a faster static scan. Linux listener attribution is best effort for explicit port queries and uses same-user socket metadata without reading command lines.

## Reporting a concern

Do not post credentials, private paths or exploit material in public issues. Share a minimal synthetic reproduction, operating system and version via a verified private channel if available. No dedicated security inbox is advertised.

## Shared snapshots

The snapshot serializer uses allowlisted observation types. It never includes free-form diagnostic text, user-selected project names, raw service labels or command lines. Variable names and their presence can still reveal internal information. Member identifiers are deterministic and can be guessed. Use `--private` to restrict the result and always review the JSON. No Envora format is an authenticated statement about another machine.

Treat snapshots as untrusted data. A two-file diff only parses the supplied files. A single-file diff performs a live scan, including recursive discovery for a recursive baseline. Use explicit scan restrictions when required. See [the comparison contract](docs/snapshots.md).
