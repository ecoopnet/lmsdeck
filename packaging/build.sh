#!/bin/sh
# Assemble the release locally on macOS. Install Rust targets first (see README).
set -eu
cd "$(dirname "$0")/.."
: "${1:?Usage: packaging/build.sh GITHUB_OWNER}"
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=/build"
export CARGO_TARGET_DIR="$PWD/target"
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
for target in aarch64-apple-darwin x86_64-apple-darwin x86_64-unknown-linux-musl aarch64-unknown-linux-musl; do
  cargo build --locked --release --target "$target"
done
python3 packaging/release.py "$1"
(cd dist/release && shasum -a 256 -c SHA256SUMS)
