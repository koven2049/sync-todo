# sync-todo

[![Release](https://img.shields.io/github/v/release/koven2049/sync-todo?label=release)](https://github.com/koven2049/sync-todo/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Platforms](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Ubuntu-lightgrey.svg)](#quick-start)

English · [简体中文](README.zh.md)　|　[Quick start](#quick-start) · [Daily use](#daily-use) · [Configuration and sync](#configuration-and-sync) · [Build from source](#build-from-source)

**Stop losing project progress inside closed AI chat sessions.**

When you juggle multiple repos and switch between Codex, Claude Code, Cursor, and Antigravity, finished items and open blockers end up buried in separate transcripts.

`sync-todo` keeps one lightweight desktop sticky note (~3 MB, Rust + system WebView) synced across your assistants. Say **`sync todo`** (or **`更新待办`**) before closing a session. Your current assistant checks off what is done and records the next steps, so the next session—or a different tool—picks up from the same list.

Tasks stay on your machine as plain `board.json` and `board.md`. No account, no cloud backend, no extra API key, and no Python or Node.js runtime needed.

| Active tasks | Completed & restore | Two-step delete |
| --- | --- | --- |
| [<img src="preview.png" width="230" alt="Active project tasks grouped by stage and direction">](preview.png) | [<img src="completed.png" width="230" alt="Completed tasks view with per-project filtering and restore buttons">](completed.png) | [<img src="confirm-delete.png" width="230" alt="Two-step confirmation dialog before removing a project list">](confirm-delete.png) |

## Quick start

### Install with an AI assistant

Paste this into Codex, Claude Code, or another assistant that can run shell commands:

```text
Install sync-todo from https://github.com/koven2049/sync-todo using scripts/install.sh (macOS/Ubuntu)
or scripts/install.ps1 (Windows). Let me pick which detected agents to connect.
```

### One-line install

- **macOS / Ubuntu**

  ```sh
  curl -fsSL https://raw.githubusercontent.com/koven2049/sync-todo/main/scripts/install.sh | sh
  ```

- **Windows (PowerShell)**

  ```powershell
  irm https://raw.githubusercontent.com/koven2049/sync-todo/main/scripts/install.ps1 | iex
  ```

Prefer a standard installer? Download `.dmg`, `Setup.exe`, or `.deb` from [Releases](https://github.com/koven2049/sync-todo/releases). On Ubuntu Desktop, the `.deb` package installs `WebKitGTK 4.1` and `AppIndicator` automatically. On first launch, the sticky note scans installed agents and lets you connect all or only the ones you want (click `⚙` anytime to change). Headless Ubuntu servers fall back to terminal selection.

## Daily use

- **Sync from chat** — Say `sync todo`, `更新待办`, or `同步进度`. Use `$sync-todo` in Codex, or `/sync-todo` in Claude Code, OpenCode, Pi, and ZCode.
- **Move & resize** — Drag the title bar to move. Drag the bottom bar to adjust height; double-click it to restore auto-height. Width stays fixed at 340 px.
- **Top-bar controls** — `⚙` manages connected agents, double-chevron folds/unfolds the note, and the pushpin toggles desktop layer vs. always-on-top (on Wayland, use your window manager menu for always-on-top).
- **Undo & safe delete** — Checking off a task shows a brief **Undo** bar; restore older items from **Completed**. Deleting a project's list requires confirming its task counts and never touches your code files.
- **Themes** — Five color swatches sit at the bottom right (Graphite, Warm White, Mint, Mist Blue, Lilac).

## Configuration and sync

All settings live in one readable file: `~/.agent-todos/config.json` (`%USERPROFILE%\.agent-todos\config.json` on Windows). Set `AGENT_TODOS_HOME` if you want a custom root directory.

- **Move data to Obsidian or a cloud drive** — Change `"data_dir"` in `config.json` to any folder (e.g. an Obsidian vault, iCloud, or OneDrive). Existing tasks migrate automatically instead of resetting to demos.
- **Optional two-computer SSH sync** — Single-machine works out of the box. To pair a second computer, run `~/.agent-todos/bin/todo pair user@host` (adjust frequency with `--interval 30`, stop with `--clear`). Offline edits merge by field version on reconnect. Headless Linux servers can run `todo sync-daemon` via `systemd --user`.

<details>
<summary>CLI subcommands and build from source</summary>

Binary path: `~/.agent-todos/bin/todo` (Windows: `%USERPROFILE%\.agent-todos\bin\todo.exe`).

| Command | Action |
| --- | --- |
| `todo show` / `todo list` | Show current project JSON / list all project keys |
| `todo agents` | List detected agents (`--interactive`, `--all`, `--none`, `--enable CSV`, `--json`) |
| `todo pair [user@host]` | Show or configure optional two-machine SSH sync |
| `todo sync` / `todo sync-daemon` | Sync once now / run background sync loop on headless Linux |
| `todo config [--path]` | Print active config path and contents |
| `todo archive-completed` / `todo restore KEY` | Archive finished projects / restore an archived project |
| `todo remove-demos` | Permanently remove built-in example projects |
| `todo uninstall [--purge-data]` | Cleanly remove app-managed skill links (leaves user files intact) |

On Windows PowerShell 5.1, set UTF-8 encoding before piping Chinese JSON:

```powershell
[Console]::InputEncoding = [Console]::OutputEncoding = $OutputEncoding = [System.Text.UTF8Encoding]::new($false)
```

#### Build from source

```sh
cargo test --no-default-features
node tests/ui_smoke_test.mjs
cargo build --release
```

</details>

[Skill definition](skill/sync-todo/SKILL.md) · [MIT License](LICENSE)
