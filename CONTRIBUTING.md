# Contributing to Envora

Use stable Rust with rustfmt and Clippy. From the repository root run

```sh
cargo build --locked
cargo run -- check .
cargo fmt --all -- --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --all-features
cargo doc --locked --no-deps
cargo build --release --locked
```

After dependencies have been fetched, `cargo test --locked --offline` works without an external connection. Some tests create temporary loopback listeners. To reproduce a report, isolate the smallest set of synthetic manifests, run once with `--no-exec --no-network --json` and compare against a regular run. Include the CLI version, platform, expected behavior, actual status and diagnostic code. Never submit private configuration or secret values.

## Pipeline

Clap parses options in `cli.rs`. The library entry point `engine::scan` resolves a root, loads validated configuration and creates an independent scope per project. Detectors interpret bounded files. Version rules evaluate probe results separately from collection. The per-run process and network caches keep repeated project scans consistent. Everything runs synchronously. Slow probes can add up, but concurrency and subprocess counts stay small.

`model::Report` groups and deduplicates results, derives counts and decides the exit status. Terminal, JSON and Markdown use that report. The CLI owns filesystem writes and error presentation.

## Adding a detector

1. Register conservative markers in `discovery.rs`. Add a category in `cli.rs` if needed.
2. Read only known files via the bounded reader. Keep detection independent from execution. Add any necessary fixed probes in `process.rs` after reviewing startup files, downloads and command dispatch.
3. Parse requirements using the ecosystem's grammar. Treat unsupported syntax as unknown. Report evidence through a scope with a stable source and a fixed suggestion. Never turn project text into a command.
4. For a new finding, allocate a new code in `model::CATALOG` and document it in `docs/diagnostics.md`. Add a fixture and test the JSON verdict, exit status, explanation and relevant safety properties. Update the support matrix.
5. Keep Cargo.lock synchronized with deliberate dependency changes.

## Native packaging

Use Python 3.12 or later and run `python3 scripts/package.py` from the repository root. On Windows run `python scripts/package.py`. This builds a native release, remaps local paths, adds license notices and tests the extracted executable outside the checkout. The archive and `SHA256SUMS` are written to `dist/`. For a static build on Linux x86-64, install the `x86_64-unknown-linux-musl` Rust target and pass `--target x86_64-unknown-linux-musl`.

CI separates compilation, packaging and verification. Download the `archives` artifact only from a completed, successful run for the exact release commit. Check the version and hashes before attaching any files to a release. The workflow never publishes a release or crate.

The packaging script collects notices from Cargo dependency sources. Additional notices in `scripts/licenses/` cover [Rust](https://github.com/rust-lang/rust/blob/master/LICENSE-MIT), [musl](https://git.musl-libc.org/cgit/musl/tree/COPYRIGHT) and [LLVM libunwind](https://github.com/llvm/llvm-project/blob/main/libunwind/LICENSE.TXT). Review these when changing toolchains.

## Comparison and transcripts

The collectors add typed facts to each project alongside diagnostics. The normal report skips these internal fields. `snapshot.rs` validates an explicit schema and canonicalizes order. `diff::compare` accepts two parsed snapshots and never performs I/O. When adding a check, extend both the producer and the validation rules, including a test for unavailable evidence.

After a release build, run `python3 scripts/demo.py` in an environment where Orbit has an incompatible Node.js version. Review the rendered SVG files and actual output before committing them. The generator escapes all transcript text. Run `actionlint .github/workflows/ci.yml` and `cargo audit` when available.
