# agent-todo

[![Release](https://img.shields.io/github/v/release/koven2049/agent-todo?label=release)](https://github.com/koven2049/agent-todo/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Platforms](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Ubuntu-lightgrey.svg)](#quick-start)

English · [简体中文](README.zh.md)　|　[Quick start](#quick-start) · [Details](#configuration-sync-and-cli)

**Running a dozen repos across AI tools? Pick up any project in seconds.**

Close a terminal and progress vanishes inside old chat logs. With `agent-todo`, type `/sync-todo`, `$sync-todo`, or `sync todo` inside **any** agent before wrapping up—one ~3 MB desktop sticky note tracks every repo's stage, done items, and next steps locally.

No account, no cloud, no extra API key, no Python or Node.js.

![Syncing multiple concurrent repos across Claude Code, Codex, and Antigravity into one desktop sticky note](docs/images/demo.gif)

### Sync from any agent

Trigger the same skill across **Claude Code**, **Codex**, **Antigravity**, **Cursor**, **OpenCode**, **Kimi**, **ZCode**, and more—everything lands on one `board.json` and `board.md`.

![Input boxes for Claude Code, Codex CLI, and Antigravity/Cursor invoking sync-todo](docs/images/agents-sync.png)

| Active tasks | Completed & restore | Two-step delete |
| --- | --- | --- |
| [<img src="docs/images/preview.en.png" width="220" alt="Active project tasks grouped by stage">](docs/images/preview.en.png) | [<img src="docs/images/completed.en.png" width="220" alt="Completed tasks with restore buttons">](docs/images/completed.en.png) | [<img src="docs/images/confirm-delete.en.png" width="220" alt="Two-step delete confirmation dialog">](docs/images/confirm-delete.en.png) |

## Quick start

- **macOS / Ubuntu**

  ```sh
  curl -fsSL https://raw.githubusercontent.com/koven2049/agent-todo/main/scripts/install.sh | sh
  ```

- **Windows (PowerShell)**

  ```powershell
  irm https://raw.githubusercontent.com/koven2049/agent-todo/main/scripts/install.ps1 | iex
  ```

Or download `.dmg`, `Setup.exe`, or `.deb` from [Releases](https://github.com/koven2049/agent-todo/releases) (on Ubuntu Desktop, `.deb` installs `WebKitGTK 4.1` and `AppIndicator` automatically). First launch scans your installed agents and lets you pick which ones to connect (`⚙` to edit anytime).

<details>
<summary>Configuration, sync, and CLI</summary>

- **Controls** — Drag title bar to move; drag bottom bar to resize height (double-click for auto-height). `⚙` manages agents, double-chevron folds, pushpin toggles desktop layer vs. always-on-top (Wayland uses the window manager menu). Five color swatches sit at the bottom right.
- **Obsidian / cloud drive** — Edit `"data_dir"` in `~/.agent-todos/config.json` (`%USERPROFILE%\.agent-todos\config.json` on Windows); existing tasks migrate automatically. Set `AGENT_TODOS_HOME` for a custom root.
- **Two-machine SSH sync** — Optional. Run `~/.agent-todos/bin/todo pair user@host` (`--interval 30`, `--clear` to stop). Offline edits merge by field version on reconnect. Headless Linux servers can run `todo sync-daemon` via `systemd --user`.
- **CLI** — `show`, `list`, `agents`, `pair`, `sync`, `sync-daemon`, `config`, `archive-completed`, `remove-demos`, `restore KEY`, `uninstall [--purge-data]`.
- **PowerShell 5.1 UTF-8** — Run `[Console]::InputEncoding = [Console]::OutputEncoding = $OutputEncoding = [System.Text.UTF8Encoding]::new($false)` before piping CJK JSON.
- **Build** — `cargo test --no-default-features && node tests/ui_smoke_test.mjs && cargo build --release`.

</details>

[Skill](skill/sync-todo/SKILL.md) · [MIT License](LICENSE)
