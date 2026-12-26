# lmsdeck

A Rust terminal UI for managing local LM Studio models over SSH. Compare context length, parallelism and memory estimates before switching a model. The interface currently uses Japanese. This is an independent project. No weights, credentials or account are bundled.

## Quick start

Install LM Studio or llmster and its [lms CLI](https://lmstudio.ai/docs/cli). The app looks for `~/.lmstudio/bin/lms`, then `lms` on PATH, and uses the local model index when offline. Build on macOS or Linux with stable Rust. Use an interactive terminal with UTF-8.

```sh
cargo build --locked --release
./target/release/lmsdeck --disk
./target/release/lmsdeck
```

## SSH

Install lmsdeck on both machines. Only the model host needs LM Studio or llmster. Use your usual OpenSSH configuration and a POSIX shell on the host.

```sh
lmsdeck --ssh myhost
lmsdeck --ssh user@myhost --list
lmsdeck --ssh myhost --who
lmsdeck --ssh myhost --disk
```

The dashboard runs on the host. All operations, including model removal, affect that machine. No public API port is required. To install only on the host, log in with SSH first and run lmsdeck there.

## Controls

Press **?** for help, **D** for disk space, **n** for recent public GGUF repositories, **i** to search/install, **U** to compare a GGUF (including standard numbered shards) with its upstream revision. **q** exits. No automatic updates. See [日本語ガイド](README.ja.md) and [packaging](packaging/README.md).

Network actions are user initiated. The feed is uncurated. Review the publisher, license, format and size before downloading. The update check uses public Hugging Face metadata, curl and OpenSSL. A matching hash confirms file identity only. GGUF files from untrusted publishers may be unsafe. Models and adapters are subject to their own licenses.

Run `cargo test --locked` and, after building release, `python3 smoke.py`. The smoke test uses a temporary model directory and a simulated CLI. MIT license.
