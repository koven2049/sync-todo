---
name: sync-todo
description: 在用户输入 /sync-todo、sync todo、更新待办、同步进度，或要求查看、归档桌面项目待办时使用。将本次会话中确认的进度和下一步增量同步到桌面项目待办便笺。
metadata:
  version: "2.0.0"
---

切换到目标项目目录后调用本机内置的 `todo` CLI（Unix 路径为 `${AGENT_TODOS_HOME:-$HOME/.agent-todos}/bin/todo`，Windows PowerShell 路径为 `if ($env:AGENT_TODOS_HOME) { "$env:AGENT_TODOS_HOME\bin\todo.exe" } else { "$env:USERPROFILE\.agent-todos\bin\todo.exe" }`）。若命令不存在，说明当前账号尚未完成初始化，提示用户运行桌面便笺或 `todo init` 后结束操作。

```sh
TODO="${AGENT_TODOS_HOME:-$HOME/.agent-todos}/bin/todo"
"$TODO" show
```

Windows PowerShell 环境（确保 UTF-8 编码）：

```powershell
[Console]::InputEncoding = [Console]::OutputEncoding = $OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$TODO = if ($env:AGENT_TODOS_HOME) { "$env:AGENT_TODOS_HOME\bin\todo.exe" } else { "$env:USERPROFILE\.agent-todos\bin\todo.exe" }
& $TODO show
```

1. 只回顾当前项目和本次会话。对照已有任务 `id`，只勾选确实已完成的工作；提取用户采纳的下一步、遗留卡点和明确要保留的想法。已撤回的需求、猜测、原始对话和凭证都不写入。仅查看时不修改。
2. 用当前客户端名称作为 `--agent`，例如 `Codex`、`Claude Code`、`Cursor`、`Windsurf`、`WorkBuddy`、`Kimi`、`Qoder`、`ZCode`、`Pi`、`DSH`、`Antigravity`、`OpenCode`。能从环境变量自动识别时可省略。CLI 自动取 Git 根目录或当前工作目录，跨项目必须先切换目录。
3. CLI 自动读取匹配的 Antigravity 单目录工作区显示名。其他 Agent 能可靠取得当前工作区正式名称时，可传 `workspace_name`（省略会话标题、年份目录名和猜测值）。仅在用户明确指定固定名称时传 `name`，手动名称优先。同步只更新显示名，项目目录保持原名。
4. 任务标题最多 30 字，按实际内容选方向（如 `前端`、`后端`、`产品`、`测试`、`修复`、`接口`、`调研`、`架构`）。未指定阶段时沿用当前阶段，新项目默认 `一阶段`。仅在确认推进到新阶段时传 `current_stage`。新任务省略 `id`，已存在任务按 `id` 提交变化字段，避免重复或覆盖其他更新。已有任务只在明确要求重开时传 `done: false`。无变化就简短说明。
5. 通过标准输入传入 UTF-8 JSON 提交本次增量（下例字段按实际情况替换）。不得直接手改 `board.json`、复制整板或用示例内容试写。

```sh
TODO="${AGENT_TODOS_HOME:-$HOME/.agent-todos}/bin/todo"
"$TODO" upsert --agent Codex <<'JSON'
{"current_stage":"二阶段","tasks":[{"id":"已有任务ID","done":true},{"title":"验证空列表布局","direction":"前端","stage":"二阶段"}]}
JSON
```

Windows PowerShell 提交示例：

```powershell
[Console]::InputEncoding = [Console]::OutputEncoding = $OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$TODO = if ($env:AGENT_TODOS_HOME) { "$env:AGENT_TODOS_HOME\bin\todo.exe" } else { "$env:USERPROFILE\.agent-todos\bin\todo.exe" }
@'
{"current_stage":"二阶段","tasks":[{"id":"已有任务ID","done":true},{"title":"验证空列表布局","direction":"前端","stage":"二阶段"}]}
'@ | & $TODO upsert --agent Codex
```

常用管理子命令：
- 完成或恢复单项：`"$TODO" set-done -- ID 1`（完成）、`"$TODO" set-done -- ID 0`（恢复）。
- 查看所有项目 key：`"$TODO" list`。
- 永久删除整组待办（须经用户二次确认）：先执行 `"$TODO" preview-delete -- KEY` 取得项目名、总任务数、未完成数和确认令牌，向用户展示并等待确认；确认后才执行 `"$TODO" delete-project --confirm TOKEN -- KEY`（仅移除看板待办记录，实际项目文件不受影响）。
- 归档与清理：`"$TODO" archive-completed` 归档全部已完成的项目，`"$TODO" archive-demos` 归档示例，`"$TODO" remove-demos` 永久清除内置示例，`"$TODO" restore KEY` 恢复归档中的项目。
- 配置与双机同步：`"$TODO" config` 查看配置文件路径，`"$TODO" pair user@host` 配置双机 SSH 同步，`"$TODO" sync` 立即与对端交换增量。

用 3–5 行向用户反馈项目与阶段、本次新增和勾掉数量、剩余任务或阻塞，以 CLI 输出为准。
