# Environment snapshots and comparison

## Workflow

Run these commands in the same project on each machine. Use matching scan options and the same revision whenever possible.

```sh
envora snapshot --output working.json
envora snapshot ./app --no-network --output app.snapshot.json
envora snapshot --private
envora diff working.json
envora diff working.json --project ./app
envora diff working.json broken.json --format markdown
envora diff working.json broken.json --only runtimes,managers --json
```

With a single file, the target is a fresh scan. A recursive baseline enables recursive target discovery. A private baseline selects private target capture. Use `--project` to fix the live root. With two files the comparison reads only those snapshots, with no discovery, config loading, subprocesses or network probes. Use `--no-exec --no-network` for a static capture. These restrictions are independent. In particular, disabling execution alone still allows local TCP probes.

The default snapshot is JSON on stdout. `--json` is equivalent. `--output` creates a new file, mode 0600 on Unix subject to umask. Avoid shell redirection to an existing path. Capture returns 0 when a snapshot was created, regardless of the diagnostic verdict. Use `--strict` with check or diff, not capture.

## Snapshot schema 1

See the [working baseline](../examples/comparison/working.json) and [broken target](../examples/comparison/broken.json). Both are fictional and contain no real host data.

| Field | Contract |
| --- | --- |
| kind, schema_version | `envora.snapshot`, integer 1 |
| envora_version | Producer version, ignored when comparing |
| private, recursive | Boolean capture settings |
| platform | OS and architecture identifiers, omitted in private mode |
| scopes | Array containing the root and any discovered members |
| scopes[].id | `.` for root, otherwise `member-` with a stable 16-digit hexadecimal key |
| stacks | Sorted project marker groups |
| incomplete | Some declarations conflicted, could not be read or hit a limit |
| checks | Facts matched by category and name within a scope |

Member IDs use FNV-1a on the display-safe, slash-normalized relative directory alone. They let checkouts under different absolute paths match. They are predictable, have a collision risk and do not provide anonymization. Duplicate identifiers are rejected. Renamed directories appear as separate scopes. No project name, file contents, credentials or variable values contribute to the key. Project identity is never authenticated. Compare snapshots from the same project.

Each fact carries `category`, `name`, `state` and `policy`. Tools may include `version` and sorted `requirements`. A numeric Rust minimum has a leading `>=`. A Rust pin is exact. Node and Python requirements use their own grammars. Unsupported declarations become the literal `unsupported`. Compatibility is recomputed using the same evaluator as a scan.

| Category | Observations |
| --- | --- |
| runtimes, managers | Known tools with available or missing state and optional measured version |
| dependencies | Local, hoisted, PnP or missing markers for Node.js and Python environments |
| environment | Present, empty or missing declared keys. Compose keys have a `compose.` prefix because they use different sources |
| ports, services | Reachable or refused. Names use a fixed service type or `tcp`, optional address-family suffix and decimal port |
| docker | CLI availability and conventional local daemon reachability |

Unknown and disabled observations are explicit. A category excluded entirely from a scan can leave no fact. A missing record is never interpreted as an absent executable. Policies are `required`, `set` (empty allowed), `optional`, `advisory`, `free` or `observe`. Unsupported file types, malformed or empty JSON, extra fields, invalid identifiers and snapshots larger than 4 MiB are rejected. The loader normalizes array order and rejects duplicate scopes, checks, stacks and requirements.

## Privacy

No timestamps, raw output, variable values, value hashes, process IDs, machine names, IP addresses, project labels or absolute paths are needed. A normal snapshot still reveals variable names, versions, requirement ranges, stack information, endpoint types and ports. Review it before sharing.

Private mode omits platform, member IDs, variable records and TCP endpoints. It retains root stack information, tool versions, requirements, dependency markers and Docker tool information. Local sockets are disabled. Private mode cannot be combined with recursive capture. Mixed-privacy comparison uses only shared fields and records a coverage gap.

## Diff schema 1

`envora.diff` contains baseline and target roles, an identity notice, a summary and an array named `differences`. Each row includes scope, category, name, display strings `before` and `after`, severity, reason and an optional suggestion. Use `baseline_check` and `target_check` for structured facts when present. Context rows such as platform changes have display values only. Absent display values are null.

- **Blocker** means a newly unmet required condition under comparable declarations.
- **Warning** covers changed requirements, unmatched records or scopes, different technology markers, and degraded advisory checks.
- **Informational** covers compatible version changes, OS or architecture changes, optional settings and recovery.
- **Incomparable** identifies a disabled, unknown or insufficiently measured check. This includes two disabled probes. A check that was skipped has no measured outcome.

The array includes incomparable rows. The summary's `differences` count equals blockers plus warnings plus informational changes. Add `incomparable` to obtain the array length. Unchanged observations are counted separately. Incomplete scopes are flagged and apparent regressions in them are treated conservatively. Equal observations may include shared failures.

Use `--only` or `--skip` with the categories above or `platform`. Identity and evidence warnings can still appear. Exit 1 means a potential blocker, or any row under `--strict`. Exit 2 indicates invalid input, 3 indicates an operational failure such as a missing file. An error in JSON mode uses the standard error envelope.
