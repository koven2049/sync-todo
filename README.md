# sync-todo · 桌面项目待办 (v2.0)

在任意已接入的 AI 编程助手里说「**更新待办**」，把本次会话做完的事、遗留卡点和下一步增量整理到同一张桌面便签。跨 macOS / Windows / Ubuntu，零运行环境依赖，换项目、换助手进度依然看得见。

[查看便签](preview.png) · [已完成与恢复](completed.png) · [整组删除确认](confirm-delete.png) · [技能说明](skill/sync-todo/SKILL.md)

## 极简安装（零依赖）

无需预先安装 Python、Node.js 或 Übersicht，安装后即可运行。

- **macOS / Ubuntu 一行命令**

  ```sh
  curl -fsSL https://raw.githubusercontent.com/koven2049/sync-todo/main/scripts/install.sh | sh
  ```

- **Windows PowerShell 一行命令**

  ```powershell
  irm https://raw.githubusercontent.com/koven2049/sync-todo/main/scripts/install.ps1 | iex
  ```

- **图形安装包**：也可前往 [GitHub Releases](https://github.com/koven2049/sync-todo/releases) 下载对应平台的安装包：
  - macOS：`.dmg`（Apple Silicon / Intel）
  - Windows：`Setup.exe`
  - Ubuntu：`.deb`（x86_64 / ARM64，**桌面版优先推荐**，可由 `apt` 自动安装所需系统依赖）
- **Ubuntu 桌面版运行库**：桌面窗口与系统托盘依赖系统的 `WebKitGTK 4.1`（`libwebkit2gtk-4.1-0`）与 `AppIndicator`（`libayatana-appindicator3-1`）。使用 `.deb` 安装会自动拉取；若改用 `install.sh` 脚本且缺少任一运行库，脚本会打印一键安装命令 `sudo apt-get install -y libwebkit2gtk-4.1-0 libayatana-appindicator3-1` 并自动回退到纯 CLI + 技能接入流程。
- **无桌面 Ubuntu 服务器**：安装脚本检测到无图形环境（或缺少桌面运行库）时，会自动退化为纯 `todo` CLI + 终端交互式勾选模式完成 AI 客户端技能接入（传入 `--yes` / `-y` 可跳过交互全选已检测客户端）。当系统存在 `systemd --user` 时，还会自动写入 `~/.config/systemd/user/agent-todo-sync.service`（运行 `todo sync-daemon` 并保留 `AGENT_TODOS_HOME`）以便后台自动执行 SSH 同步。

## 首次启动与 Agent 接入

首次启动弹出 **340px** 桌面便签卡片时，会自动扫描本机已安装的 AI 编程客户端，默认全选已检测到的客户端，你可以**全部或部分勾选接入**。

- **后续随时增删**：点击便签顶栏 `⚙` 按钮，或通过系统托盘菜单「**管理接入的 Agent…**」重新勾选；也可在终端执行 `todo agents --interactive`。
- **支持客户端**：Claude Code、Codex、Antigravity、Gemini CLI、Cursor、Windsurf、OpenCode、Kimi Code、WorkBuddy、Qoder、ZCode、Pi、DSH 及通用 `.agents` 目录。
- **安全边界**：仅写入并清理受管标记文件，不会覆盖你原有的自定义同名技能。

## 目录结构与独立配置

默认全部数据与程序自包含在 `~/.agent-todos/`（Windows 为 `%USERPROFILE%\.agent-todos\`，支持通过环境变量 `AGENT_TODOS_HOME` 覆写）：

```text
~/.agent-todos/
├── config.json              # 独立配置文件
├── bin/
│   ├── todo(.exe)           # 核心 CLI（供 Agent 与终端调用）
│   └── agent-todo(.exe)     # Tauri 2 桌面便签与托盘宿主
├── ui/
│   └── index.html           # 便签界面资源
├── skill/
│   └── sync-todo/
│       └── SKILL.md         # 同步给各 AI 客户端的技能规范
├── state/
│   └── view.json            # 本机窗口位置、高度、主题与折叠状态
└── data/
    ├── board.json           # 结构化看板数据（支持并发锁与原子写入）
    └── board.md             # 自动同步导出的可读 Markdown 看板
```

### `config.json` 配置说明

```json
{
  "data_dir": "~/.agent-todos/data",
  "ui": {
    "autostart": true,
    "always_on_top": false,
    "width": 340
  },
  "sync": {
    "peer": "",
    "interval_sec": 30,
    "ssh_cmd": "ssh",
    "remote_todo_cmd": "~/.agent-todos/bin/todo"
  },
  "skills": {
    "onboarded": true,
    "enabled": ["claude-code", "codex"],
    "extra_dirs": []
  }
}
```

- **迁往 Obsidian / iCloud / OneDrive**：将 `data_dir` 修改为网盘或 Obsidian 仓库中的子目录（例如 `~/Library/Mobile Documents/com~apple~CloudDocs/AgentTodos` 或 `~/Obsidian/Vault/Todos`），即可随云盘同步并直接查看 `board.md`。
- **单机零配置 & 可选双机 SSH 增量同步**：默认 `sync.peer` 为空，单机开箱即用，不做复杂组网。如需在两台主机间同步，只需修改 `sync.peer` 或运行 `todo pair user@host`（配合 `--interval` 设置间隔，最低 10 秒）启用可选的**双机 SSH 增量同步**；支持离线各自修改，恢复连通后按项目、任务 ID 与字段版本自动双向合并（执行 `todo pair --clear` 可关闭）。
- **`skills.extra_dirs`**：可追加额外的自定义技能扫描目录。

## 日常速查

### 1. 会话触发与交互

| 入口 / 动作 | 说明 |
| --- | --- |
| 全部已接入客户端 | 在对话中说 `更新待办`、`同步进度` 或 `sync todo` |
| Codex | `$sync-todo` 或直接说「更新待办」 |
| Claude Code、Pi、OpenCode、ZCode | `/sync-todo`（ZCode 也可用 `/skill sync-todo`） |
| 移动便签 | 按住顶栏「项目待办」标题拖动（折叠态也可拖动） |
| 调整高度 | 拖动底边调整高度，双击底边恢复自动高度（宽度固定 340px） |
| 折叠 | 点顶栏右上角**双箭头图标**（`收起 / 展开`）折叠整张便签；点项目名称或箭头折叠单个项目 |
| 置顶 | 点顶栏右上角**图钉图标**（`置顶 / 取消置顶`）在桌面层与窗口置顶间切换（Ubuntu Wayland 会话由系统窗口菜单控制置顶） |
| 5 套主题 | 点击右下角 5 个色点切换：**石墨 / 暖白 / 薄荷 / 雾蓝 / 丁香** |
| 完成与撤销 | 勾选任务后移入已完成，底部短暂出现「撤销」按钮 |
| 恢复任务 | 切到顶部「已完成」视图（支持按项目筛选），点「恢复」或取消勾选；提示条右侧 `×` 可永久关闭提示 |
| 整组删除 | 点项目右侧垃圾桶图标，在弹窗核对项目名、总项数和未完成数后点「永久删除」确认（仅删看板记录，不删本地代码文件） |

### 2. `todo` 常用 CLI 子命令

Unix 路径为 `~/.agent-todos/bin/todo`（建议将 `~/.agent-todos/bin` 加入 `PATH`），Windows 为 `%USERPROFILE%\.agent-todos\bin\todo.exe`：

| 命令 | 用途 |
| --- | --- |
| `todo show` | 输出当前工作目录对应项目的待办状态（JSON） |
| `todo list` | 列出看板中的所有项目及 `key` |
| `todo pair [user@host]` | 查看或配置双机 SSH 同步对端（支持 `--interval <SEC>` 与 `--clear`） |
| `todo agents` | 查看已扫描客户端；可加 `--interactive` 交互勾选、`--all`、`--none`、`--enable CSV` 或 `--json` |
| `todo config` | 打印生效配置与 `data_dir` 路径（加 `--path` 仅输出 `config.json` 路径） |
| `todo sync` | 立即与 `sync.peer` 执行一次双向 SSH 增量同步 |
| `todo sync-daemon` | 在无桌面服务器按配置间隔持续运行 SSH 双向同步（可配合 `systemd --user` 使用） |
| `todo archive-completed` | 归档所有任务均已完成的项目 |
| `todo remove-demos` | 永久移除内置示例项目（若想保留恢复入口请用 `todo archive-demos`） |
| `todo restore <KEY>` | 按 `todo list` 返回的 `key` 恢复已归档项目 |
| `todo uninstall` | 移除所有托管的客户端技能链接（加 `--purge-data --yes` 会清理受管程序与看板目录，保留无关用户文件） |

> **Windows PowerShell UTF-8 说明**：Windows PowerShell 5.1 默认管道编码可能并非 UTF-8。在终端向 `todo.exe upsert` 传入中文 JSON 或读取 `todo.exe show` 输出前，建议先执行：
> ```powershell
> [Console]::InputEncoding = [Console]::OutputEncoding = $OutputEncoding = [System.Text.UTF8Encoding]::new($false)
> ```
> （或直接使用 PowerShell 7 `pwsh`。）

## 开发与构建

```sh
# 运行 Rust 核心单元与集成测试（无需 GUI 系统依赖）
cargo test --no-default-features

# 运行前端界面冒烟测试
node tests/ui_smoke_test.mjs

# 构建 Release 产物（CLI 与桌面端）
cargo build --release
```
