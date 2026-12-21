# sync-todo

[![Release](https://img.shields.io/github/v/release/koven2049/sync-todo?label=release)](https://github.com/koven2049/sync-todo/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Platforms](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Ubuntu-lightgrey.svg)](#快速开始)

[English](README.md) · 简体中文　|　[快速开始](#快速开始) · [日常操作](#日常操作) · [配置与多机同步](#配置与多机同步) · [源码构建](#源码构建)

**别让项目进度烂在关闭的 AI 对话记录里。**

同时开着几个项目，在 Codex、Claude Code、Cursor、Antigravity 之间来回切换时，做完了什么、还卡在哪一步，终端一关就散落各处。

`sync-todo` 在桌面上贴一张轻量便笺（约 3 MB，Rust + 系统自带 WebView）。会话结束前说一句 **`更新待办`** 或 **`sync todo`**，当前助手会自动勾掉已完成事项、补上下一步和卡点；下次新开会话或换个工具，接着同一份清单继续干。

数据全部以明文 `board.json` 和 `board.md` 留在本机。无需注册账号、不依赖云服务、不另配大模型 Key，也不需要提前装 Python 或 Node.js。

| 当前待办 | 已完成与恢复 | 整组删除确认 |
| --- | --- | --- |
| [<img src="preview.png" width="230" alt="按阶段和方向分组的项目待办清单">](preview.png) | [<img src="completed.png" width="230" alt="按项目筛选的已完成列表与恢复按钮">](completed.png) | [<img src="confirm-delete.png" width="230" alt="删除整组待办前的二次确认框">](confirm-delete.png) |

## 快速开始

### 交给 AI 助手安装

把下面这段话发给能在本机执行命令的 Codex 或 Claude Code：

```text
请从 https://github.com/koven2049/sync-todo 安装 sync-todo（macOS/Ubuntu 用 scripts/install.sh，
Windows 用 scripts/install.ps1）。需要接入哪些本机 Agent 由我来勾选。
```

### 终端一行安装

- **macOS / Ubuntu**

  ```sh
  curl -fsSL https://raw.githubusercontent.com/koven2049/sync-todo/main/scripts/install.sh | sh
  ```

- **Windows (PowerShell)**

  ```powershell
  irm https://raw.githubusercontent.com/koven2049/sync-todo/main/scripts/install.ps1 | iex
  ```

也可以直接去 [Releases](https://github.com/koven2049/sync-todo/releases) 下载 `.dmg`、`Setup.exe` 或 `.deb`。Ubuntu 桌面版优先推荐 `.deb`，会自动拉齐 `WebKitGTK 4.1` 和 `AppIndicator`。首次打开便笺会自动扫描已安装的 Agent，默认全选，你可以全部或只勾一部分（后续点顶栏 `⚙` 随时增删）。无桌面 Ubuntu 服务器自动走终端交互勾选。

## 日常操作

- **对话同步**　直接说 `更新待办`、`同步进度` 或 `sync todo`。Codex 支持 `$sync-todo`，Claude Code / OpenCode / Pi / ZCode 支持 `/sync-todo`。
- **移动与缩放**　按住标题栏拖动位置；拖动底部短横条调整高度，双击恢复自动高度（宽度固定 340 px）。
- **顶栏按钮**　`⚙` 管理接入的 Agent，双箭头收起/展开便笺，图钉切换桌面贴底与窗口置顶（Wayland 下由系统窗口菜单控制置顶）。
- **撤销与安全删除**　勾选后底部短暂出现「撤销」，历史项可在「已完成」随时恢复；整组删除须二次核对数量，只删待办记录，不动本地代码文件。
- **主题配色**　右下角 5 个色点切换：石墨 / 暖白 / 薄荷 / 雾蓝 / 丁香。

## 配置与多机同步

配置集中在 `~/.agent-todos/config.json`（Windows 为 `%USERPROFILE%\.agent-todos\config.json`）。可通过环境变量 `AGENT_TODOS_HOME` 指定其他安装目录。

- **迁到 Obsidian 或云盘**　修改 `config.json` 里的 `"data_dir"`（例如 Obsidian 库、iCloud 或 OneDrive 目录），已有任务会自动迁移过去，不会重置成示例。
- **可选双机 SSH 同步**　默认单机开箱即用。想连第二台电脑，运行 `~/.agent-todos/bin/todo pair user@host`（`--interval` 设间隔，最低 10 秒；`--clear` 关闭）。离线各自修改，恢复连通后按字段版本自动双向合并；无桌面 Linux 服务器可通过 `systemd --user` 跑 `todo sync-daemon`。

<details>
<summary>CLI 常用命令与源码构建</summary>

命令路径：`~/.agent-todos/bin/todo`（Windows：`%USERPROFILE%\.agent-todos\bin\todo.exe`）。

| 命令 | 说明 |
| --- | --- |
| `todo show` / `todo list` | 查看当前项目 JSON / 列出全部项目与 key |
| `todo agents` | 扫描与管理客户端（`--interactive`、`--all`、`--none`、`--enable CSV`、`--json`） |
| `todo pair [user@host]` | 查看或配置可选双机 SSH 同步 |
| `todo sync` / `todo sync-daemon` | 立即同步一次 / 无桌面 Linux 后台同步守护 |
| `todo config [--path]` | 打印配置文件路径与内容 |
| `todo archive-completed` / `todo restore KEY` | 归档已全部完成的项目 / 恢复归档项目 |
| `todo remove-demos` | 永久清除内置示例项目 |
| `todo uninstall [--purge-data]` | 安全卸载应用受管链接（保留用户自有文件） |

Windows PowerShell 5.1 管道传中文 JSON 前请先设 UTF-8：

```powershell
[Console]::InputEncoding = [Console]::OutputEncoding = $OutputEncoding = [System.Text.UTF8Encoding]::new($false)
```

#### 源码构建

```sh
cargo test --no-default-features
node tests/ui_smoke_test.mjs
cargo build --release
```

</details>

[技能说明](skill/sync-todo/SKILL.md) · [MIT 许可证](LICENSE)
