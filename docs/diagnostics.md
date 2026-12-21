# Diagnostic contract

`envora --json` and `envora check --format json` emit one UTF-8 JSON object. No styling or status banners are included. Collect stdout even when the process exits with a failed check. Use `--output` with a new filename to export instead. Terminal presentation options do not filter JSON or Markdown.

## Schema version 1

| Field | Type | Meaning |
| --- | --- | --- |
| schema_version | integer | 1 for this contract |
| version | string | Envora executable version |
| project | object | Root name, scope and stacks |
| members | array of objects | Nested projects using the same fields |
| summary | object | Counts of passed, warnings, errors, skipped, unknown and info |
| diagnostics | array of objects | Findings from all scopes |

A project has a string `name`, a relative `scope` (`.` for the root) and a `stacks` array of marker group names. Each finding includes string fields `code`, `category`, `name`, `status`, `message`, `source` and `scope`. Optional string fields `required`, `detected` and `suggestion` are null when unavailable. The source can be a filename, a source pair, `PATH`, `config`, `CLI` or `.`. A category describes the finding, while the CLI filters select ecosystem checks.

Consumers should match on code, status and scope. Messages and presentation order may evolve. The summary counts diagnostics after deduplication. Errors preventing a report use `schema_version`, integer `exit_code` and string `error` on stdout when JSON is selected. Human help and version requests are separate from diagnostic output.

| Status | Summary field | Meaning |
| --- | --- | --- |
| pass | passed | The stated check succeeded |
| warn | warnings | Possible problem or optional requirement |
| fail | errors | Confirmed unmet requirement |
| unknown | unknown | Insufficient or unsafe evidence |
| skip | skipped | Disabled or inapplicable check |
| info | info | Context without a verdict |

The default failure policy counts `fail`. Strict mode adds `warn` and `unknown`. Code ED053 takes precedence and returns 3. Other policy failures return 1, invalid arguments or configuration return 2, and operational failures return 3. Otherwise the exit status is 0.

## Code reference

Use `envora explain ED002` for a single entry. Codes identify the finding, while status carries severity.

| Code | Finding | Interpretation |
| --- | --- | --- |
| ED000 | Tool available | The selected executable or its package metadata supplied a usable version, or a requested probe was disabled. |
| ED001 | Missing tool | No matching executable was found on PATH. Install the tool or activate the correct toolchain and check PATH. |
| ED002 | Version mismatch | The selected version does not meet the declaration. Required features or APIs may be unavailable. Compare the reported source with the active version manager before switching versions. |
| ED003 | Conflicting requirements | Version declarations disagree. Reconcile the listed sources before choosing a runtime. |
| ED004 | Project evidence | A project marker or declaration was found. Static evidence alone cannot establish installation or compatibility. |
| ED010 | Missing package manager | The project names a package manager that could not be found. Check its installation and PATH. |
| ED011 | Manager conflict | Different lockfiles or declarations point to different managers. Confirm the intended workflow with the project maintainers. |
| ED012 | Dependency indicators | Installation markers are only hints. Workspaces, custom locations and alternative installers can change the layout. |
| ED013 | Virtual environment | A virtual environment isolates Python dependencies. Its presence does not verify installed packages or the active interpreter. |
| ED020 | Environment file | Templates suggest expected configuration. The shell can supply variables even if a local file is absent. |
| ED021 | Missing variable | A named variable was not found. Check the template and shell, then obtain any required settings through a trusted channel. |
| ED022 | Empty variable | An assignment exists but has no value. Check whether the application allows empty strings. |
| ED023 | Duplicate assignment | A key occurs more than once in the same file. Remove ambiguity before relying on loader precedence. |
| ED024 | Variable present | A named setting is available. Contents are neither validated nor reported. |
| ED025 | Unclear dotenv syntax | Malformed or unsupported input prevents reliable interpretation. Check quotes, key names and assignment syntax. |
| ED030 | Docker CLI missing | Docker use may be optional. Check the project workflow and Docker installation. |
| ED031 | Docker daemon | Only the conventional local Unix socket is probed. Check Docker Desktop, socket permissions and the chosen context. |
| ED032 | Compose plugin | Check the Docker Compose v2 plugin installation. Custom paths may be undetected. |
| ED033 | Compose metadata | Static analysis covers a subset of Compose. Review profiles, substitutions and published ports. |
| ED034 | Compose file reference | A referenced local file or context is missing or could not be verified safely. |
| ED040 | Port occupied | A loopback listener may be an existing development server. Confirm ownership before selecting a different port. |
| ED041 | Service unreachable | A local TCP connection was refused. Check service startup and published host ports. |
| ED042 | Local TCP observation | A TCP handshake does not verify identity, authentication or health. Non-loopback interfaces are outside this check. |
| ED050 | Invalid project metadata | A project file could not be parsed as expected. Check its syntax and field types. |
| ED051 | Unsupported requirement | A declaration cannot be compared safely offline. Check aliases, syntax and version manager configuration. |
| ED052 | Input unavailable | A file could not be read safely. Check its type, size, encoding and permissions. |
| ED053 | No project detected | No supported marker was found. Specify a project directory explicitly or add project configuration. |
| ED060 | Probe timed out | A tool exceeded the time limit. Verify its startup behavior or increase --timeout. |
| ED061 | Permission denied | The operating system denied access. Check local permissions without elevating Envora. |
| ED062 | Probe inconclusive | A tool was unsafe to run, failed, or returned unexpected output. Check its origin and version manually. |
| ED063 | Scan limited | Resource limits prevented a complete scan. Select a smaller project scope. |

See [snapshot and diff schemas](snapshots.md) for the separate sharing formats.
