#!/bin/sh
set -eu

SYNC_TODO_REPO="${SYNC_TODO_REPO:-koven2049/agent-todo}"
ROOT="${AGENT_TODOS_HOME:-$HOME/.agent-todos}"
FROM_DIR=""
ASSUME_YES=0

usage() {
  cat <<'EOF'
Usage: install.sh [--from-dir <dir>] [--yes]

Options:
  --from-dir <dir>  Install from a local directory or archive folder (offline test)
  --yes, -y         Non-interactive mode; enable all detected/registered agents
  -h, --help        Show this help message
EOF
}

while [ $# -gt 0 ]; do
  case "$1" in
    --from-dir)
      if [ $# -lt 2 ]; then
        printf 'Error: --from-dir requires a directory argument\n' >&2
        exit 1
      fi
      FROM_DIR="$2"
      shift 2
      ;;
    --from-dir=*)
      FROM_DIR="${1#*=}"
      shift
      ;;
    --yes|-y)
      ASSUME_YES=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      printf 'Error: unknown argument: %s\n' "$1" >&2
      usage >&2
      exit 1
      ;;
  esac
done

OS="$(uname -s)"
ARCH="$(uname -m)"

case "$OS" in
  Darwin)
    case "$ARCH" in
      arm64|aarch64) PLATFORM="macos-arm64" ;;
      x86_64|amd64)  PLATFORM="macos-x86_64" ;;
      *)
        printf 'Error: unsupported macOS architecture: %s\n' "$ARCH" >&2
        exit 1
        ;;
    esac
    ;;
  Linux)
    case "$ARCH" in
      x86_64|amd64)  PLATFORM="linux-x86_64" ;;
      aarch64|arm64) PLATFORM="linux-arm64" ;;
      *)
        printf 'Error: unsupported Linux architecture: %s\n' "$ARCH" >&2
        exit 1
        ;;
    esac
    ;;
  *)
    printf 'Error: unsupported OS: %s\n' "$OS" >&2
    exit 1
    ;;
esac

TMP_DIR="$(mktemp -d)"
cleanup() {
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT INT TERM

install_file() {
  src="$1"
  dst="$2"
  mode="$3"
  dst_dir="$(dirname "$dst")"
  mkdir -p "$dst_dir"
  tmp_dst="$dst.tmp.$$"
  cp "$src" "$tmp_dst"
  chmod "$mode" "$tmp_dst"
  mv -f "$tmp_dst" "$dst"
}

has_lib() {
  lib_name="$1"
  if command -v ldconfig >/dev/null 2>&1; then
    if ldconfig -p 2>/dev/null | grep -Fq "$lib_name"; then
      return 0
    fi
  fi
  for libdir in /lib /usr/lib /usr/local/lib /lib/x86_64-linux-gnu /usr/lib/x86_64-linux-gnu /lib/aarch64-linux-gnu /usr/lib/aarch64-linux-gnu /lib64 /usr/lib64; do
    if [ -e "$libdir/$lib_name" ]; then
      return 0
    fi
  done
  return 1
}

has_linux_gui_libs() {
  has_lib "libwebkit2gtk-4.1.so.0" || return 1
  if has_lib "libayatana-appindicator3.so.1" || has_lib "libappindicator3.so.1"; then
    return 0
  fi
  return 1
}

can_open_tty() {
  [ -r /dev/tty ] && [ -w /dev/tty ] && (: </dev/tty) 2>/dev/null
}

run_cli_agents_onboarding() {
  if [ "$ASSUME_YES" -eq 1 ]; then
    "$ROOT/bin/todo" agents --all
  elif can_open_tty; then
    "$ROOT/bin/todo" agents --interactive </dev/tty
  fi
}

launch_gui_and_verify() {
  mkdir -p "$ROOT/state"
  nohup "$ROOT/bin/agent-todo" >"$ROOT/state/gui.log" 2>&1 &
  LAUNCH_PID=$!
  sleep 0.6
  if ! kill -0 "$LAUNCH_PID" 2>/dev/null; then
    LAUNCH_EXIT=0
    wait "$LAUNCH_PID" 2>/dev/null || LAUNCH_EXIT=$?
    if [ "$LAUNCH_EXIT" -ne 0 ]; then
      printf 'Warning: agent-todo GUI exited immediately (exit %s). Check log: %s\n' "$LAUNCH_EXIT" "$ROOT/state/gui.log" >&2
      run_cli_agents_onboarding
    fi
  fi
}

setup_linux_headless_sync_unit() {
  if ! command -v systemctl >/dev/null 2>&1; then
    return 0
  fi
  if ! systemctl --user --version >/dev/null 2>&1; then
    return 0
  fi

  SYSTEMD_USER_DIR="$HOME/.config/systemd/user"
  SERVICE_PATH="$SYSTEMD_USER_DIR/agent-todo-sync.service"
  mkdir -p "$SYSTEMD_USER_DIR"
  cat > "$SERVICE_PATH" <<EOF
[Unit]
Description=AgentTodo SSH Sync Daemon
After=network-online.target

[Service]
Type=simple
Environment=AGENT_TODOS_HOME=$ROOT
ExecStart="$ROOT/bin/todo" sync-daemon
Restart=on-failure
RestartSec=10

[Install]
WantedBy=default.target
EOF

  if [ "${NO_AUTOSTART:-0}" != "1" ]; then
    if systemctl --user daemon-reload >/dev/null 2>&1 && systemctl --user enable --now agent-todo-sync.service >/dev/null 2>&1; then
      printf 'Enabled systemd user sync service: agent-todo-sync.service\n'
    else
      printf 'Installed systemd user unit: %s\n' "$SERVICE_PATH"
      printf 'Enable background sync manually when a user systemd session is active:\n'
      printf '  systemctl --user daemon-reload && systemctl --user enable --now agent-todo-sync.service\n'
    fi
  else
    printf 'Installed systemd user unit: %s\n' "$SERVICE_PATH"
    printf 'Enable background sync with:\n'
    printf '  systemctl --user enable --now agent-todo-sync.service\n'
  fi
}

PKG_DIR=""
if [ -n "$FROM_DIR" ]; then
  if [ ! -d "$FROM_DIR" ]; then
    printf 'Error: --from-dir does not exist: %s\n' "$FROM_DIR" >&2
    exit 1
  fi
  if [ -f "$FROM_DIR/bin/todo" ]; then
    PKG_DIR="$FROM_DIR"
  elif [ -f "$FROM_DIR/sync-todo-$PLATFORM.tar.gz" ]; then
    mkdir -p "$TMP_DIR/pkg"
    tar -xzf "$FROM_DIR/sync-todo-$PLATFORM.tar.gz" -C "$TMP_DIR/pkg"
    PKG_DIR="$TMP_DIR/pkg"
  else
    printf 'Error: %s must contain bin/todo or sync-todo-%s.tar.gz\n' "$FROM_DIR" "$PLATFORM" >&2
    exit 1
  fi
else
  ARCHIVE_URL="https://github.com/$SYNC_TODO_REPO/releases/latest/download/sync-todo-$PLATFORM.tar.gz"
  ARCHIVE_PATH="$TMP_DIR/sync-todo-$PLATFORM.tar.gz"
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL "$ARCHIVE_URL" -o "$ARCHIVE_PATH"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "$ARCHIVE_PATH" "$ARCHIVE_URL"
  else
    printf 'Error: curl or wget is required to download sync-todo\n' >&2
    exit 1
  fi
  mkdir -p "$TMP_DIR/pkg"
  tar -xzf "$ARCHIVE_PATH" -C "$TMP_DIR/pkg"
  PKG_DIR="$TMP_DIR/pkg"
fi

if [ ! -f "$PKG_DIR/bin/todo" ]; then
  printf 'Error: bin/todo not found in package (%s)\n' "$PKG_DIR" >&2
  exit 1
fi

# Stop any running v1/v2 instance before replacing binaries or migrating data
pkill -f "$ROOT/AgentTodo.app/Contents/MacOS/AgentTodo" 2>/dev/null || true
pkill -f "$ROOT/bin/agent-todo" 2>/dev/null || true

mkdir -p "$ROOT/bin" "$ROOT/ui" "$ROOT/skill/sync-todo"

install_file "$PKG_DIR/bin/todo" "$ROOT/bin/todo" 0755

if [ -f "$PKG_DIR/bin/agent-todo" ]; then
  install_file "$PKG_DIR/bin/agent-todo" "$ROOT/bin/agent-todo" 0755
fi

if [ -f "$PKG_DIR/ui/index.html" ]; then
  install_file "$PKG_DIR/ui/index.html" "$ROOT/ui/index.html" 0644
fi

if [ -f "$PKG_DIR/skill/sync-todo/SKILL.md" ]; then
  install_file "$PKG_DIR/skill/sync-todo/SKILL.md" "$ROOT/skill/sync-todo/SKILL.md" 0644
fi

if [ "$OS" = "Darwin" ]; then
  xattr -dr com.apple.quarantine "$ROOT/bin" 2>/dev/null || true

  # Clean up legacy Übersicht widget and LaunchAgents without ever touching board.json
  LEGACY_WIDGET="$HOME/Library/Application Support/Übersicht/widgets/agent-todo-sticky"
  if [ -e "$LEGACY_WIDGET" ] || [ -L "$LEGACY_WIDGET" ]; then
    rm -rf "$LEGACY_WIDGET"
  fi

  UID_NUM="$(id -u)"
  for legacy_label in local.agent-todos.sync local.agent-todos.desktop; do
    launchctl bootout "gui/$UID_NUM/$legacy_label" 2>/dev/null || true
    rm -f "$HOME/Library/LaunchAgents/$legacy_label.plist"
  done
fi

export AGENT_TODOS_HOME="$ROOT"
"$ROOT/bin/todo" init >/dev/null

# Clean up obsolete v1 symlinks pointing to skill-sync-todo / sync-todo.md and v1 runtime artifacts
for legacy_dir in \
  "$HOME/.claude/skills/sync-todo" \
  "$HOME/.codex/skills/sync-todo" \
  "$HOME/.gemini/skills/sync-todo" \
  "$HOME/.gemini/config/skills/sync-todo" \
  "$HOME/.gemini/antigravity/skills/sync-todo" \
  "$HOME/.gemini/antigravity-cli/skills/sync-todo" \
  "$HOME/.config/opencode/skills/sync-todo" \
  "$HOME/.cursor/skills/sync-todo" \
  "$HOME/.codeium/windsurf/skills/sync-todo" \
  "$HOME/.workbuddy/skills/sync-todo" \
  "$HOME/.kimi/skills/sync-todo" \
  "$HOME/.kimi-code/skills/sync-todo" \
  "$HOME/.qoder/skills/sync-todo" \
  "$HOME/.qoder-cn/skills/sync-todo" \
  "$HOME/.zcode/skills/sync-todo" \
  "$HOME/.pi/agent/skills/sync-todo" \
  "$HOME/.dsh/skills/sync-todo" \
  "$HOME/.zcode/commands/sync-todo.md" \
  "$HOME/.pi/agent/prompts/sync-todo.md" \
  "$HOME/.config/opencode/commands/sync-todo.md"
do
  if [ -L "$legacy_dir" ]; then
    target_ref="$(readlink "$legacy_dir" 2>/dev/null || true)"
    case "$target_ref" in
      *"/skill-sync-todo"*|*"/.agent-todos/sync-todo.md"*)
        rm -f "$legacy_dir"
        ;;
    esac
  fi
done

for obsolete in AgentTodo.app pin pinned skill-sync-todo sync-todo.md sync.json; do
  if [ -e "$ROOT/$obsolete" ] || [ -L "$ROOT/$obsolete" ]; then
    rm -rf "$ROOT/$obsolete"
  fi
done

ln -sfn bin/todo "$ROOT/todo"

IS_DESKTOP=0
if [ "$OS" = "Darwin" ]; then
  IS_DESKTOP=1
elif [ -n "${DISPLAY:-}" ] || [ -n "${WAYLAND_DISPLAY:-}" ]; then
  IS_DESKTOP=1
fi

if [ "$IS_DESKTOP" -eq 1 ] && [ -x "$ROOT/bin/agent-todo" ]; then
  if [ "$OS" = "Linux" ] && ! has_linux_gui_libs; then
    printf 'Warning: missing required Linux desktop libraries (WebKitGTK 4.1 / AppIndicator).\n' >&2
    printf 'Recommended: install the .deb package from GitHub Releases to resolve dependencies automatically,\n' >&2
    printf 'or install the runtime libraries with:\n' >&2
    printf '  sudo apt-get install -y libwebkit2gtk-4.1-0 libayatana-appindicator3-1\n' >&2
    run_cli_agents_onboarding
  else
    if [ "$ASSUME_YES" -eq 1 ]; then
      "$ROOT/bin/todo" agents --all
    fi

    if [ "${NO_AUTOSTART:-0}" != "1" ]; then
      if [ "$OS" = "Darwin" ]; then
        UID_NUM="$(id -u)"
        PLIST_DIR="$HOME/Library/LaunchAgents"
        PLIST_PATH="$PLIST_DIR/local.agent-todos.app.plist"
        mkdir -p "$PLIST_DIR"
        launchctl bootout "gui/$UID_NUM/local.agent-todos.app" 2>/dev/null || true
        cat > "$PLIST_PATH" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>local.agent-todos.app</string>
  <key>ProgramArguments</key>
  <array>
    <string>$ROOT/bin/agent-todo</string>
  </array>
  <key>EnvironmentVariables</key>
  <dict>
    <key>AGENT_TODOS_HOME</key>
    <string>$ROOT</string>
  </dict>
  <key>RunAtLoad</key>
  <true/>
</dict>
</plist>
EOF
        if [ "${NO_LAUNCH:-0}" != "1" ]; then
          if ! launchctl bootstrap "gui/$UID_NUM" "$PLIST_PATH" 2>/dev/null; then
            launch_gui_and_verify
          fi
        fi
      else
        AUTOSTART_DIR="$HOME/.config/autostart"
        DESKTOP_PATH="$AUTOSTART_DIR/agent-todo.desktop"
        mkdir -p "$AUTOSTART_DIR"
        cat > "$DESKTOP_PATH" <<EOF
[Desktop Entry]
Type=Application
Version=1.0
Name=AgentTodo
Comment=AI agent sticky note and shared todo board
Exec=env AGENT_TODOS_HOME="$ROOT" "$ROOT/bin/agent-todo"
Terminal=false
X-GNOME-Autostart-enabled=true
EOF
        chmod 0644 "$DESKTOP_PATH"
        if [ "${NO_LAUNCH:-0}" != "1" ]; then
          launch_gui_and_verify
        fi
      fi
    elif [ "${NO_LAUNCH:-0}" != "1" ]; then
      launch_gui_and_verify
    fi
  fi
else
  run_cli_agents_onboarding
  if [ "$OS" = "Linux" ] && [ "$IS_DESKTOP" -eq 0 ]; then
    setup_linux_headless_sync_unit
  fi
fi

printf 'Installed sync-todo (%s)\n' "$PLATFORM"
printf 'CLI:    %s\n' "$ROOT/bin/todo"
printf 'Config: %s\n' "$ROOT/config.json"
