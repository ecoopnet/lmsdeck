#!/bin/sh
# Assemble the release locally on macOS. Install Rust targets first (see README).
set -eu
cd "$(dirname "$0")/.."
: "${1:?Usage: packaging/build.sh GITHUB_OWNER}"
# Remap all local source paths, including a project-local Cargo cache.
sep=$(printf '\037')
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/build${sep}--remap-path-prefix=$PWD=/src${sep}--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"

export CARGO_TARGET_DIR="$PWD/target"
command -v zig >/dev/null || { echo "Install Zig 0.15.2 to build Linux packages." >&2; exit 1; }
tools="$CARGO_TARGET_DIR/cross-tools"
mkdir -p "$tools"
for name in x86_64-linux-musl-cc aarch64-linux-musl-cc zig-ar; do
  cp packaging/zig-cc "$tools/$name"
done
export CC_x86_64_unknown_linux_musl="$tools/x86_64-linux-musl-cc"
export CC_aarch64_unknown_linux_musl="$tools/aarch64-linux-musl-cc"
export AR_x86_64_unknown_linux_musl="$tools/zig-ar"
export AR_aarch64_unknown_linux_musl="$tools/zig-ar"
# rust-lld does not link Zig's UBSan runtime. Emit inline traps for these checks.
export CFLAGS_x86_64_unknown_linux_musl="-fsanitize-trap=undefined"
export CFLAGS_aarch64_unknown_linux_musl="-fsanitize-trap=undefined"
export ZIG_GLOBAL_CACHE_DIR="$CARGO_TARGET_DIR/zig-cache"
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
for target in aarch64-apple-darwin x86_64-apple-darwin x86_64-unknown-linux-musl aarch64-unknown-linux-musl; do
  cargo build --locked --release --target "$target"
done
python3 packaging/release.py "$1"
(cd dist/release && shasum -a 256 -c SHA256SUMS)
