# agent-todo

[![Release](https://img.shields.io/github/v/release/koven2049/agent-todo?label=release)](https://github.com/koven2049/agent-todo/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Platforms](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Ubuntu-lightgrey.svg)](#快速开始)

[English](README.md) · 简体中文　|　[快速开始](#快速开始) · [更多说明](#配置同步与-cli)

**几十个项目并行开发，换天换工具，一眼接上当前进度。**

终端一关，做完的事和遗留卡点全埋在历史对话里。结束会话前在**任意** Agent 里输一句 `/sync-todo`、`$sync-todo` 或「更新待办」，所有项目的阶段、已完成和下一步都会汇总到同一张约 3 MB 的桌面便笺。

不注册、不上云、不配 API Key，也不用装 Python 或 Node.js。

![在 Claude Code、Codex 和 Antigravity 之间切换多个并行项目并实时同步到桌面便签](docs/images/demo.zh.gif)

### 从任意 Agent 同步

同一份技能支持 **Claude Code**、**Codex**、**Antigravity**、**Cursor**、**OpenCode**、**Kimi**、**ZCode** 等主流工具，统一写进本机 `board.json` 和 `board.md`。

![在 Claude Code、Codex CLI 和 Antigravity/Cursor 三个输入框中触发同步](docs/images/agents-sync.zh.png)

| 当前待办 | 已完成与恢复 | 整组删除确认 |
| --- | --- | --- |
| [<img src="preview.png" width="220" alt="按阶段和方向分组的待办列表">](preview.png) | [<img src="completed.png" width="220" alt="按项目筛选的已完成列表与恢复按钮">](completed.png) | [<img src="confirm-delete.png" width="220" alt="整组删除前的二次确认弹窗">](confirm-delete.png) |

## 快速开始

- **macOS / Ubuntu**

  ```sh
  curl -fsSL https://raw.githubusercontent.com/koven2049/agent-todo/main/scripts/install.sh | sh
  ```

- **Windows (PowerShell)**

  ```powershell
  irm https://raw.githubusercontent.com/koven2049/agent-todo/main/scripts/install.ps1 | iex
  ```

也可以去 [Releases](https://github.com/koven2049/agent-todo/releases) 下载 `.dmg`、`Setup.exe` 或 `.deb`（Ubuntu 桌面版推荐 `.deb`，自动补齐 `WebKitGTK 4.1` 和 `AppIndicator`）。首次打开自动扫描本机 Agent，可全选也可只勾部分（后续点顶栏 `⚙` 随时改）。

<details>
<summary>配置、同步与 CLI</summary>

- **交互操作**　拖标题栏移动；拖底边调高，双击恢复自动高度。顶栏 `⚙` 管 Agent，双箭头收起/展开，图钉切换桌面层与置顶（Wayland 下由系统窗口菜单控制）。右下角 5 个色点换肤。
- **Obsidian / 云盘**　修改 `~/.agent-todos/config.json`（Windows：`%USERPROFILE%\.agent-todos\config.json`）里的 `"data_dir"`，旧任务自动迁移。可通过 `AGENT_TODOS_HOME` 指定安装根目录。
- **可选双机 SSH 同步**　默认单机即用。运行 `~/.agent-todos/bin/todo pair user@host`（`--interval 30`、`--clear` 关闭），离线修改重连后按字段版本自动合并。无桌面 Linux 可用 `systemd --user` 跑 `todo sync-daemon`。
- **常用子命令**　`show`、`list`、`agents`、`pair`、`sync`、`sync-daemon`、`config`、`archive-completed`、`remove-demos`、`restore KEY`、`uninstall [--purge-data]`。
- **PowerShell 5.1 中文编码**　管道传中文 JSON 前先执行 `[Console]::InputEncoding = [Console]::OutputEncoding = $OutputEncoding = [System.Text.UTF8Encoding]::new($false)`。
- **源码构建**　`cargo test --no-default-features && node tests/ui_smoke_test.mjs && cargo build --release`。

</details>

[技能说明](skill/sync-todo/SKILL.md) · [MIT 许可证](LICENSE)
