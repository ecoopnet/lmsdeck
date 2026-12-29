# lmsdeck

Manage LM Studio models from a terminal on macOS, Linux or Windows. Run lmsdeck on the model host, connect over SSH, or point it at a running HTTP API. An API client needs only the lmsdeck executable.

[日本語ガイド](README.ja.md) · [Releases](https://github.com/ecoopnet/lmsdeck/releases) · [Packaging guide](https://github.com/ecoopnet/lmsdeck/blob/main/packaging/README.md)

![lmsdeck showing a sample catalog with two active models, context length and parallel requests](docs/media/lmsdeck-en.png)

## Get started

```sh
brew install ecoopnet/tap/lmsdeck
lmsdeck --doctor
lmsdeck
```

If you already have a server URL, try `lmsdeck --api https://studio.example.org --doctor` with your own host. Omit `--doctor` to open the dashboard. Press **?** for available shortcuts, **L** for languages, or **q** to quit. Use a UTF-8 terminal of at least 32 × 10 cells. We recommend 80 × 24 or larger.

### See it in action

Choose an unloaded model, press **d** to review its folders, then press **Esc** to keep it. Press **L** to switch languages without restarting. The demo uses a sample catalog and leaves all files in place.

![Keyboard demo of selecting a model, canceling Move to Trash and switching from English to Japanese and back](docs/media/lmsdeck-en.gif)

[Watch the MP4](https://github.com/ecoopnet/lmsdeck/releases/download/v0.2.1/lmsdeck-0.2.1-demo-en.mp4) · [日本語のデモ](README.ja.md#操作デモ)

## Install

Choose one method. Check the version with `lmsdeck --version`. When downloading release files, verify them against `SHA256SUMS`.

| Platform | Package |
|---|---|
| macOS, Apple silicon or Intel | Homebrew or the matching `darwin-arm64` or `darwin-x64` archive |
| Linux, ARM64 or x86-64 | Homebrew, a standalone `linux-arm64` or `linux-x64` archive, or a local Debian package |
| Windows, ARM64 or x64 | Extract the matching Windows ZIP and run `.\lmsdeck.exe --doctor` in PowerShell |
| macOS and Linux with npm or Bun | Install the release tarball with either command below |

The [v0.2.1 release](https://github.com/ecoopnet/lmsdeck/releases/tag/v0.2.1) includes standalone binaries. On macOS and Linux, extract the appropriate `.tar.gz` and put `lmsdeck` in a directory on your `PATH`. macOS binaries are not notarized. Windows packages are unsigned.

```sh
npm install -g https://github.com/ecoopnet/lmsdeck/releases/download/v0.2.1/lmsdeck-0.2.1.tgz
bun add -g https://github.com/ecoopnet/lmsdeck/releases/download/v0.2.1/lmsdeck-0.2.1.tgz

# Debian or Ubuntu, from the directory containing the downloaded file
sudo apt install "./lmsdeck_0.2.1-1_$(dpkg --print-architecture).deb"

# Build from a checkout with stable Rust and a native C compiler
cargo install --locked --path .
```

## Check your setup

Run `lmsdeck --doctor` in the same terminal you plan to use. It reports the operating system, CPU, connection type and model count without loading a model. A count of zero is valid on an empty server. Look for **Live** for local commands or **API v1** for native API management. A cached list does not confirm a live connection.

| What you see | What to check |
|---|---|
| Cannot find `lms` | Run `lms --version` on the model host, set `LMSDECK_LMS` to the full executable path, or specify the API URL. |
| Cannot reach the server | Start the LM Studio server and check its host, port and TLS certificate. On another machine, loopback refers to that machine. Use a reachable URL or the SSH tunnel below. |
| Access denied | Check the token and the server permissions. Listing models may be permitted even when loading is disabled. |
| Unknown status or fewer shortcuts | Check the reported protocol. Use the native server URL for management, or run the CLI on the model host. |

For an API-only Windows client, extract the ZIP, open a terminal in that folder and replace the example URL with your own.

```powershell
$env:LMSDECK_API = 'https://studio.example.org'
.\lmsdeck.exe --doctor
.\lmsdeck.exe
```

## Choose a connection

| Feature | Local CLI or SSH | Native REST v1 | REST v0 | OpenAI-compatible |
|---|---|---|---|---|
| Browse, filter and refresh | Yes | Yes | Yes | Yes |
| Loaded models | Yes | Yes | When reported | Unknown |
| Context and parallel requests | Edit both | Read reported values, set context on load | Read reported context | Unavailable |
| Load and download | Yes | With server permission | No | No |
| Unload | Idle check or force | Force only | No | No |
| Queue, connections, memory estimates, disk usage and file operations | Subject to host support | No | No | No |

### On the model host

Install LM Studio or llmster with the [lms CLI](https://lmstudio.ai/docs/cli). Run `lmsdeck --local --doctor` to check which executable is used. Discovery checks the absolute path in `LMSDECK_LMS`, then `~/.lmstudio/bin/lms` (`lms.exe` on Windows), then absolute directories on `PATH`. You can set `LMSDECK_MODELS_DIR` to the absolute path of a custom model directory for disk reporting.

The local catalog uses `lms ls --llm --json` and `lms ps --json`. Older CLIs can fall back to `lms ls --json`. The dashboard lists local language models. API catalogs can include additional types such as embeddings. If instance status is unavailable, the dashboard becomes read-only. When the CLI is offline, an existing LM Studio index may provide a cached list. Start LM Studio and press **r** to refresh.

### From an API client

Start the [LM Studio server](https://lmstudio.ai/docs/developer/rest/quickstart) on the host. Use the actual address and port shown there. These examples use the default loopback port.

```sh
lmsdeck --api                              # http://127.0.0.1:1234
lmsdeck --api http://localhost:1234 --list
lmsdeck --api https://studio.example.org/team/api/v1 --who
lmsdeck --api http://localhost:1234/v1 --list
```

To reuse a connection, set `LMSDECK_API`. The command-line URL takes precedence. Without a setting or a CLI, lmsdeck probes the default loopback server without credentials. Use `--local` to stay on the local CLI. An explicit API connection never falls back to the client's files, memory readings or CLI.

A server root tries [native v1](https://lmstudio.ai/docs/developer/rest/list), then legacy v0, then [OpenAI-compatible models](https://lmstudio.ai/docs/developer/openai-compat/models) when an endpoint is missing. Append `/api/v1`, `/api/v0` or `/v1` to choose one protocol. Reverse proxy prefixes are supported. An authentication failure stops discovery. A **?** means the server did not report whether the model is loaded.

For [authenticated servers](https://lmstudio.ai/docs/developer/core/authentication), provide a bearer token in `LMSDECK_API_TOKEN` through your environment or secret manager. Use HTTPS or a loopback address. For a private CA, set `LMSDECK_CA_CERT` to a PEM file containing the trusted CA certificates for this connection. This replaces the built-in trust roots for that connection. lmsdeck does not follow redirects or use environment proxies. If you change servers, update the URL and token together.

```sh
# Forward a private server through SSH. Keep this terminal open.
ssh -N -L 127.0.0.1:9123:127.0.0.1:1234 studio
# In another terminal
lmsdeck --api http://127.0.0.1:9123
```

On native v1, press **Enter** on an unloaded model. Leave the context blank to use the server default. **i** starts a server-side download after confirmation. Use **r** to check its progress. Leaving the progress view does not stop the download. **F** requires you to type `force`. The API cannot confirm that an instance is idle. Check with other users before interrupting work.

## Language

lmsdeck follows the terminal locale. It reads the first nonempty value of `LC_ALL`, `LC_MESSAGES`, then `LANG`. For example, `LANG=ja_JP.UTF-8` selects Japanese when neither higher-priority variable is set. An unsupported or missing locale, including `C` or `POSIX`, falls back to English.

Press **L**, type a number or language code, and press Enter to switch for the current session. On a small screen, press End to reach the bottom of the list first.

| Code | Language | Code | Language |
|---|---|---|---|
| `en` | English | `es` | Español |
| `ja` | 日本語 | `de` | Deutsch |
| `zh-CN` | 简体中文 | `fr` | Français |
| `zh-TW` | 繁體中文 | `pt-BR` | Português (Brasil) |
| `ko` | 한국어 | `ru` | Русский |

```sh
lmsdeck --lang ja
lmsdeck --lang fr --help
lmsdeck --lang auto
export LMSDECK_LANG=de
```

An explicit `--lang` overrides `LMSDECK_LANG`. Use `--lang auto` to follow the terminal locale even if an override is set. An invalid explicit choice produces an error. Run `unset LMSDECK_LANG` to remove the environment override. With `--ssh`, the client passes its selected language to the host.

Model names, paths, external command output and system errors retain their original text. Force unload still requires the word `force` in every language.

## Connect over SSH

Install lmsdeck on both machines. Only the host needs LM Studio. Use an OpenSSH alias for custom ports, keys or jump hosts. The host needs a POSIX shell and the CLI. Use the direct API for a Windows host without a POSIX shell. Use v0.2.0 or later on both ends to pass the selected language to the host.

```sh
lmsdeck --ssh studio
lmsdeck --lang ja --ssh user@studio --list
lmsdeck --ssh studio --who
lmsdeck --ssh studio --disk
lmsdeck --ssh studio --version
```

Check the hostname in the dashboard before making changes. Downloads, model operations, file removal and resource measurements all happen on the host. You can keep the LM Studio API port private. To install lmsdeck only on the host, log in with SSH first and run it there.

## Local and SSH shortcuts

Press **?** in the dashboard for the keys available on your connection. Ctrl+Z and moving files to the Trash are Unix-only. API connection attribution requires `lsof` and OS permission. The Linux Trash action needs `gio`.

| Keys | Action |
|---|---|
| ↑ / ↓ or k / j, g / G | Move through the list or jump to the first or last model. |
| /, Enter, Esc | Filter by model or publisher, apply the filter, or clear it. |
| Enter | Load a model alongside the current ones or edit a loaded instance. |
| s | Switch models. Choose which instance to unload if several are running. |
| p, e | Edit context length and parallel requests, or preview a memory estimate. |
| u, F | Unload normally, or type `force` to bypass the activity check. |
| w | Inspect instance status, queue counts and visible API connections. |
| i, n, U | Search and install, browse recent public GGUF repositories, or check for updates. |
| d | Review the folders of an unloaded model and choose **Cancel** or **Move to Trash**. |
| D | Inspect model storage, system and home volumes. |
| r, L, ?, q | Refresh, change language, show help or quit. |
| Ctrl+Z | Suspend the dashboard in a job-control shell. Run `fg` to resume. |

### Move a model to the Trash

Press **d** on an unloaded model in the local or SSH dashboard. **Cancel** is selected initially. Use **Tab** or **← →** to choose a button, then press **Enter**. You can also click a button in terminals that support mouse events. **Esc** closes the dialog. There is no word to type.

Read the full list of folders, including any matching hard-linked copies. On a small screen, select **Next page**, scroll or press **End** to reach the final page. The selection returns to **Cancel** when the page changes. lmsdeck checks the model index, folder contents and loaded instances again before moving anything. Extra files or another quantization in the same folder will block the move. Over SSH, the Trash belongs to the host. Press **r** to refresh the list after LM Studio rescans the folders.

### Review a change

For a new local load, lmsdeck uses the saved context length if available. Otherwise it suggests 4,096 tokens or the lower advertised maximum. The first suggestion for parallel requests is one. Type a value or use ← and → to adjust it. Tab changes fields. Enter advances to the estimate. Compare the current and proposed settings, press **v** for raw output or **e** to edit again. Scroll to the bottom before pressing **y** to apply. Esc cancels.

Estimates come from `lms load --estimate-only`. The total includes GPU memory. Current usage is also an estimate. On macOS, wired memory is system-wide. Estimated headroom assumes some inactive memory can be reclaimed. LM Studio's guardrails remain in effect. Disk sizes use decimal GB and memory estimates use GiB.

Reloading clears the conversation cache. If the new load fails, lmsdeck tries to restore the previous instance. Avoid concurrent changes. A normal unload stops if the model is busy, has queued requests or has unknown status. **Force unload can interrupt other users.** It targets one instance and LM Studio can still refuse it. Connections shown by `--who` may be idle and cannot reliably identify who owns a queued request.

### Downloads and updates

The public feed is uncurated. Check the publisher, license, format and size before downloading. On the host, the installer opens `lms get --select`. Update checks send a repository name to Hugging Face after confirmation and use curl and OpenSSL to compare GGUF files, including numbered shards. A matching SHA-256 verifies file identity only. A different revision can be installed separately. Existing copies stay in place. Emptying the Trash is a separate step.

## Development

```sh
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo build --release --locked
LMSDECK_TEST_ALL_SIZES=1 cargo test --release --locked ui::
python3 api_smoke.py
python3 portable_smoke.py
python3 language_smoke.py
python3 smoke.py
python3 hub_smoke.py
```

The commands above use a POSIX shell. The API smoke test also runs on Windows. macOS and Linux use OpenSSL for the private-CA test. No test needs a real model.

The build checks every catalog in `locales/` against English for missing or extra keys, blank messages and mismatched placeholders. Tests measure terminal cells and check that wrapped messages retain their text. CI renders all ten languages across local and API views at every width from 32 to 160 columns, at 10, 14, 15, 19, 20 and 24 rows. The terminal tests use temporary homes and simulated services.

lmsdeck is an independent project under the MIT license. It includes no model weights, credentials or accounts.
