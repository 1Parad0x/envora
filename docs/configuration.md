# Configuration

Envora needs no configuration. Run `envora init --dry-run` to see the starter file. Run `envora init` in the project directory to create it. Both commands use the current directory. Existing files and links are never replaced.

The following is a complete example. Use just the tables relevant to your project.

```toml
docker_required = false

[project]
name = "Orbit"
package_manager = "pnpm"

[checks]
node = true
python = true
rust = true
environment = true
ports = true
docker = true

[runtimes]
node = ">=22 <25"
python = ">=3.11,<3.14"
rust = "1.85"

[environment]
template = ".env.example"
files = [".env", ".env.local"]
required = ["DATABASE_URL", "SESSION_SECRET"]
optional = ["SENTRY_DSN"]

[[ports]]
name = "Development server"
port = 4310
expect = "free"

[[services]]
name = "PostgreSQL"
port = 5432
required = true
```

## Precedence and scope

1. An explicit path fixes the scan root. Without one, discovery checks up to 16 directories, stopping at a Git boundary. Environment and version files alone do not select a parent.
2. `--config ./policy.toml` replaces the root's `.envora.toml`. Relative CLI paths resolve from the working directory. With `--recursive`, each nested project gets its own files and configuration. Settings do not cascade.
3. `--only` selects categories even when disabled in the file. `--skip` excludes them. They are mutually exclusive. Subcommands constrain the selection. For example, `env` only evaluates environment settings. `--skip docker` also excludes Compose-derived inputs. Disabling the Docker tool check in TOML still allows the separate environment and ports checks to read Compose.
4. An explicit project name wins over manifest and folder names. A configured runtime adds a requirement, so a conflicting manifest remains visible. Rust uses a numeric minimum. Python uses PEP 440 specifiers. Node.js uses npm ranges. Manager preference goes from `project.package_manager` through manifest evidence to a unique lockfile and workspace hints. Choose npm, pnpm, yarn or bun.
5. The process environment takes precedence over files, including when a process variable is empty. Later files win. By default Envora reads `.env`, `.env.local`, then `.env.development`. This is a diagnostic convention. Frameworks may differ. Template names are the union of `.env.example`, `.env.sample`, `.env.template` and `.env.dist` unless one template is selected. Configured filenames must be simple local names beginning with `.env.` or exactly `.env`. No paths, commands or expansions.
6. Required keys must be present and nonempty. Optional keys produce information only. Other template keys produce warnings if missing or empty. Compose substitution uses the process and the scope's `.env` independently. `${KEY?message}` requires presence and `${KEY:?message}` also rejects empty strings. Defaults impose no requirement. Nested expressions and full Compose interpolation are outside the supported subset.

## TCP expectations

Use `expect = "observe"` for a neutral observation, `"free"` to warn about an existing listener or `"listening"` for a required endpoint. A service is a named listening endpoint with `required = false` by default. A refused optional connection yields a warning. A successful connection only establishes that something accepted TCP. No service credentials are sent. Only IPv4 and IPv6 loopback are checked. Non-loopback bindings, protocol identity and bind availability remain unverified.

Unknown fields, invalid ports, conflicting expectations and overlapping required and optional keys return exit code 2. A malformed nested configuration also stops the scan. Use a smaller explicit root to isolate it.

## Validation and Docker policy

Set top-level `docker_required = true` to require both the Docker CLI and the conventional local daemon socket. A missing CLI, inaccessible socket or permission denial becomes a failure. A disabled or unsupported transport still cannot establish a verdict. Do not combine this setting with `checks.docker = false`.

Use unique required keys, optional keys and filenames. A missing explicitly configured value file produces a warning. A nonempty template value is an example, never loaded as an actual setting. Use unique ports within each list. Unsupported version expressions produce ED051 and an unknown verdict. The scanner compares a workspace member's inherited Rust minimum only when it can read the parent workspace within the selected root.
