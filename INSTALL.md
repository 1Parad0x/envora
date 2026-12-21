# Install Envora

Choose a build for your operating system and CPU. Verify the archive against the SHA256SUMS file from the same release before extracting it.

- Linux — run `sha256sum --check --ignore-missing SHA256SUMS`. The x86-64 musl build can run without glibc.
- macOS — run `shasum -a 256 <archive>` and compare the result with the matching line in SHA256SUMS.
- Windows — in PowerShell, run `Get-FileHash -Algorithm SHA256 .\<archive>.zip` with the actual filename and compare the hash.

Extract the archive. Place `envora` or `envora.exe` in a directory on PATH. On Unix you can copy the executable to `~/.local/bin` if it is on PATH. On Windows you can also run `.\envora.exe --version` directly from its folder.

Run `envora --version`, then `envora check .` inside a project. For unfamiliar checkouts start with `envora --no-exec --no-network`.

These archives are unsigned. If your system restricts unsigned executables, build from the corresponding source checkout with stable Rust using `cargo install --path . --locked`.
