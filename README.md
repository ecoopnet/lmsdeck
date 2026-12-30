# lmsdeck

Manage LM Studio models from a terminal on macOS, Linux or Windows. Run lmsdeck on the model host, connect over SSH, or point it at a running HTTP API. You can manage a server through its API without installing LM Studio on the client.

[日本語ガイド](README.ja.md) · [Releases](https://github.com/ecoopnet/lmsdeck/releases) · [Packaging guide](https://github.com/ecoopnet/lmsdeck/blob/main/packaging/README.md)

![lmsdeck showing a sample catalog with two active models, context length and parallel requests](docs/media/dashboard-en.png)

## Get started

```sh
brew install ecoopnet/tap/lmsdeck
lmsdeck --doctor
lmsdeck
```

If you already have a server URL, try `lmsdeck --api https://studio.example.org --doctor` with your own host. Omit `--doctor` to open the dashboard. Press **n** to find models, **?** for the full list of shortcuts (including **L** for languages), or **q** to quit. Use a UTF-8 terminal of at least 32 × 10 cells. We recommend 80 × 24 or larger.

### See it in action

Press **d** to review a loaded model, unload it and move its files to the Trash. Press **z** to restore the files and reload the previous settings. The demo uses an isolated test catalog and simulated LM Studio commands.

![Unloading a sample model, moving it to Trash, restoring its files and reloading its settings](docs/media/lmsdeck-en.gif)

[Watch the MP4](https://github.com/ecoopnet/lmsdeck/releases/download/v0.3.0/lmsdeck-0.3.0-demo-en.mp4) · [日本語のデモ](README.ja.md#操作デモ)

## Install

Choose one method. Check the version with `lmsdeck --version`. When downloading release files, verify them against `SHA256SUMS`.

| Platform | Package |
|---|---|
| macOS, Apple silicon or Intel | Homebrew or the matching `darwin-arm64` or `darwin-x64` archive |
| Linux, ARM64 or x86-64 | Homebrew, a standalone `linux-arm64` or `linux-x64` archive, or a local Debian package |
| Windows, ARM64 or x64 | Extract the matching Windows ZIP and run `.\lmsdeck.exe --doctor` in PowerShell |
| macOS and Linux with npm or Bun | Install the release tarball with either command below |

The [v0.3.0 release](https://github.com/ecoopnet/lmsdeck/releases/tag/v0.3.0) includes standalone binaries. On macOS and Linux, extract the appropriate `.tar.gz` and put `lmsdeck` in a directory on your `PATH`. macOS binaries are not notarized. Windows packages are unsigned.

```sh
npm install -g https://github.com/ecoopnet/lmsdeck/releases/download/v0.3.0/lmsdeck-0.3.0.tgz
bun add -g https://github.com/ecoopnet/lmsdeck/releases/download/v0.3.0/lmsdeck-0.3.0.tgz

# Debian or Ubuntu, from the directory containing the downloaded file
sudo apt install "./lmsdeck_0.3.0-1_$(dpkg --print-architecture).deb"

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

Press **?** in the dashboard for the keys available on your connection. Ctrl+Z is Unix-only. Model removal and undo require a macOS or Linux host. API connection attribution requires `lsof` and OS permission. The Linux Trash action needs `gio`.

| Keys | Action |
|---|---|
| ↑ / ↓ or k / j, g / G | Move through the list or jump to the first or last model. |
| /, Enter, Esc | Filter by model or publisher, apply the filter, or clear it. |
| Enter | Load a model alongside the current ones or edit a loaded instance. |
| s | Switch models. Choose which instance to unload if several are running. |
| p, e | Edit context length and parallel requests, or preview a memory estimate. |
| u, F | Unload normally, or type `force` to bypass the activity check. |
| w | Inspect instance status, queue counts and visible API connections. |
| n | [Find models on Hugging Face](#find-models-on-hugging-face). |
| i, U | Install by name or URL, or check for updates to the selected model. |
| d | Review the selected model, unload if needed, then choose Trash or permanent deletion. |
| z | Undo the most recent move to Trash in this session. |
| D | Inspect model storage, system and home volumes. |
| r, L, ?, q | Refresh, change language, show help or quit. |
| Ctrl+Z | Suspend the dashboard in a job-control shell. Run `fg` to resume. |

### Remove or restore a model

With `--ssh`, the **model host** must run lmsdeck v0.3.0 or later to use these steps. HTTP API connections cannot remove local files.

1. Select a model and press **d**. Check the quantization and the folder on the host. If the model is loaded, review the instance IDs and choose **Unload**. All listed instances must be idle with an empty queue. **w** shows activity. A later cancellation leaves these instances unloaded.
2. Choose **Move to Trash** to keep a recovery option. **Delete…** opens a separate, irreversible **Delete permanently** confirmation. Both screens start on **Cancel**. Use **Tab** or **← →** and **Enter**, or click a button. **Esc** cancels. On short screens use **Next page**, scroll or press **End** to reach the actions.
3. After a move, press **z** on the result screen or dashboard and confirm **Restore files**. If this operation unloaded the model, you can then choose **Reload** with the previous IDs, context lengths and parallel settings. Skipping or failing to reload leaves the restored files in place. The prompt cache cannot be recovered.

![Choose between Cancel, Move to Trash and permanent deletion after reviewing the model folder and disk space](docs/media/remove-en.png)

Only the selected model folder is affected. lmsdeck follows a Hub alias to a unique local index entry and checks the file list and identities. Other hard-linked folders stay intact. The space estimate excludes data still linked elsewhere and uses logical file sizes. Trash only frees space when emptied. Extra files, symlinks, other variants in the same directory and ambiguous or changed entries block removal. Press **r** after LM Studio rescans the model directory.

Undo keeps a single receipt in memory until you exit or move another model to Trash. It requires read and write access to the host's home Trash on the same filesystem. lmsdeck verifies the original files and refuses to overwrite a new download. If the Trash is inaccessible or a receipt is no longer available, use the host's Trash. A failed Trash operation never switches to permanent deletion.

### Review a change

For a new local load, lmsdeck uses the saved context length if available. Otherwise it suggests 4,096 tokens or the lower advertised maximum. The first suggestion for parallel requests is one. Type a value or use ← and → to adjust it. Tab changes fields. Enter advances to the estimate. Compare the current and proposed settings, press **v** for raw output or **e** to edit again. Scroll to the bottom before pressing **y** to apply. Esc cancels.

Estimates come from `lms load --estimate-only`. The total includes GPU memory. Current usage is also an estimate. On macOS, wired memory is system-wide. Estimated headroom assumes some inactive memory can be reclaimed. LM Studio's guardrails remain in effect. Disk sizes use decimal GB and memory estimates use GiB.

### Concurrent changes and active requests

A second lmsdeck cannot start a change while another one holds the lock. **Changes do not queue.** You can still inspect models and run estimates. An approval becomes stale if another lmsdeck starts a change while you are reviewing it, even if the model later looks the same. Wait for the other operation to finish, press **r** and review again.

- The lock covers the same OS user on the same machine. Local CLI and loopback API connections share it. Other API URLs are grouped by host, across ports and paths. With **--ssh** the lock is on the machine running the remote binary. Different users, client machines, host aliases and older builds before v0.3.0 can act independently.
- The lock covers loads, unloads, switches, reloads, local downloads, revision installs, file removal and undo. For API downloads it covers submission only. The server can keep working after the request returns. The lock file contains only a change counter. The OS releases the lock when the handle closes.
- Before a normal unload, reload or switch, lmsdeck checks twice that the selected instance is idle and its queue is empty. Missing activity data blocks the operation. It also checks the selected model and configuration again. **F** bypasses the activity check and can interrupt other users. It still checks the instance and respects the lock.
- Reloading clears the conversation cache. If the state changes after unloading, lmsdeck stops before the next load. If a load command fails, it attempts to restore the previous instance only if the expected remaining instances and original model still match. A failed verification never triggers a second unload.

The LM Studio GUI, OpenCode and other clients do not take this lock. A new request can arrive between the last check and [LM Studio’s unload request](https://lmstudio.ai/docs/developer/rest/unload), or [automatically reload a model](https://lmstudio.ai/docs/developer/core/ttl-and-auto-evict). Pause new requests when an interruption would be costly. Use **w** to check activity and **r** to refresh. Connections in **--who** can be idle and cannot reliably identify the owner of a queued request.

### Find models on Hugging Face

Press **n** from the dashboard. The browser requests up to 100 public, ungated repositories from the [Hugging Face Hub](https://huggingface.co/docs/hub/en/api). It starts with the newest GGUF repositories from [lmstudio-community](https://huggingface.co/lmstudio-community). The date is the creation date of the repository. A new conversion can appear before a newly released base model.

![Sample Hub results with separate model, publisher and date columns and a highlighted selection](docs/media/catalog-en.png)

| Key | Action |
|---|---|
| **Tab** | Pick a source with ↑↓ and Enter. Browse GGUF from lmstudio-community, MLX from [mlx-community](https://huggingface.co/mlx-community), or either format across all publishers. |
| **/** | Search the selected source. Enter submits the term. Submit an empty field to clear it. On the dashboard, / only filters the current LM Studio list. |
| **s**, **r** | Toggle newest vs. most downloaded, or refresh both the host list and the Hub results. |
| **m** | Hide or show ✓ matches. A match requires the same owner and repository in a model ID or folder. Renamed copies and short keys can be missed. No usage history is tracked. |
| **↑↓**, **Enter** | Select a result and inspect its full link, publisher, creation date, download count and license when available. Use Page Up/Down or g/G to navigate. |
| **i** | From details, continue to the host’s version selector or the [native v1 download](https://lmstudio.ai/docs/developer/rest/download) confirmation. Other connections are browse-only. |
| **Esc**, **?** | Esc returns to the previous screen or cancels a pending request. ? shows the shortcuts. |

The browser uses `curl` on the machine running lmsdeck (the host with `--ssh`). Requests include the filters and any submitted search term. The LM Studio token and the local inventory stay out of the request. You can browse before installing a single model. lmsdeck does not review uploads or guarantee compatibility. Verify the publisher, license, format and size before downloading.

### Downloads and updates

Press **i** on the dashboard or in a catalog entry to choose a model variant with `lms get --select`. macOS and Linux hosts display recognized download progress in a single panel. Resizing the terminal, including over SSH, rearranges the percentage, transferred size, speed and time remaining. **Ctrl+C** requests cancellation. **Ctrl+Z** suspends the foreground interface and `fg` resumes it. Other prompts are still handled by `lms`. Windows and hosts without an available pseudo-terminal use the native picker with line wrapping disabled during the command.

**U** shows progress for each file when fetching a separate revision. Native API downloads use the server's job status. Press **r** to refresh that view.

Update checks send a repository name to Hugging Face after confirmation and use curl and OpenSSL to compare GGUF files, including numbered shards. A matching SHA-256 verifies file identity only. A different revision can be installed separately. Existing copies stay in place. Emptying the Trash is a separate step.

## Development

Use Rust 1.89 or later. Run the terminal smoke tests one at a time. The concurrency test opens multiple terminals against a temporary CLI and a loopback HTTP server.

```sh
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo build --release --locked
LMSDECK_TEST_ALL_SIZES=1 cargo test --release --locked ui::
python3 api_smoke.py
python3 concurrency_smoke.py
python3 download_smoke.py
python3 portable_smoke.py
python3 language_smoke.py
python3 smoke.py
python3 hub_smoke.py
```

The commands above use a POSIX shell. The API smoke test also runs on Windows. macOS and Linux use OpenSSL for the private-CA test. No test needs a real model. The `hub_smoke.py` runner also executes `removal_smoke.py` with a disposable model directory, a simulated SSH command and a test-only Trash helper.

The build checks every catalog in `locales/` against English for missing or extra keys, blank messages and mismatched placeholders. Tests measure terminal cells and check that wrapped messages retain their text. CI renders all ten languages across local, API and Hub views at every width from 32 to 160 columns, at 10, 14, 15, 19, 20 and 24 rows. The terminal tests use temporary homes and simulated services.

lmsdeck is an independent project under the MIT license. It includes no model weights, credentials or accounts.
