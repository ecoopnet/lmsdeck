# Packaging lmsdeck

Build from a clean checkout on macOS with stable Rust, Xcode Command Line Tools, Zig 0.15.2 on PATH, Python 3, OpenSSL, Ruby and npm. Run these commands from the repository root. Replace `ecoopnet` if you maintain a fork.

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin x86_64-unknown-linux-musl aarch64-unknown-linux-musl
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo build --locked --release
python3 api_smoke.py
python3 concurrency_smoke.py
python3 download_smoke.py
python3 portable_smoke.py
python3 language_smoke.py
python3 smoke.py
python3 hub_smoke.py
packaging/build.sh ecoopnet
cargo package --locked
```

The build creates four standalone archives, two Debian packages, one npm/Bun archive, a Homebrew formula and SHA256SUMS under `dist/release`. The Linux executables use musl. The npm launcher selects a bundled binary without downloading code during installation. The workflow builds and tests artifacts without publishing them.

Each binary archive includes `THIRD-PARTY-NOTICES.txt` from the target-specific Cargo dependency graph. The Debian copyright file includes the same notices. Packaging stops for manual review if a dependency lacks a recognizable license file. Keep the Cargo package cache available when assembling the binaries.

## Windows

The Windows jobs build and test a native executable on each architecture using stable MSVC Rust. Build from a directory outside your user profile and set `CARGO_HOME` to a separate build directory outside that profile. Native dependencies may embed their source paths in diagnostics. The workflow uses the runner's temporary directory.

Run `python packaging/windows.py` after the native release build. It checks for user profile paths, validates the PE header, verifies the version and creates the ZIP. Use the Windows ZIPs from the same commit as the Unix builds. Include the ZIPs, source archive and Cargo package when computing the final release checksums.

## Release checklist

1. Verify the version, licenses, repository owner, Debian maintainer address and package names. Complete any macOS signing and notarization before packaging.
2. Check the Cargo file list with `cargo package --list`. Verify checksums and test the archives, language selection, SSH and local commands on each platform.
3. After approval, attach the artifacts to the matching GitHub release tag. Verify all four archive URLs and hashes before updating `homebrew-tap/Formula/lmsdeck.rb`. npm and crates.io require separate publication and account checks.
4. Use `sudo apt install ./<filename>.deb` for a downloaded Debian package. Bare package names require a separately maintained signed APT repository.
