use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::error::ErrorKind;
use clap::{Args, Parser, Subcommand};
use fs2::FileExt;
use regex::Regex;

use crate::{agents, board, config};

#[derive(Debug, Parser)]
#[command(
    name = "todo",
    version,
    about = "Cross-platform AI agent sticky note and shared todo board CLI"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Show the current project's todo status as JSON
    Show,
    /// Export the board to board.md and print its path
    Export,
    /// List all projects as JSON
    List,
    /// Archive all projects whose tasks are all completed
    ArchiveCompleted,
    /// Archive built-in demo projects
    ArchiveDemos,
    /// Restore an archived project by key
    Restore {
        /// Project key
        key: String,
    },
    /// Permanently remove built-in demo projects
    RemoveDemos,
    /// Toggle a task's completion status by ID
    Toggle {
        /// Task ID
        id: String,
    },
    /// Set a task's completion status explicitly (0 or 1)
    SetDone {
        /// Task ID
        id: String,
        /// Completion state: 0 (open) or 1 (done)
        done: String,
    },
    /// Preview project deletion and generate a confirmation token (read-only)
    PreviewDelete {
        /// Project key
        key: String,
    },
    /// Delete a project using a confirmation token from preview-delete
    DeleteProject {
        /// Confirmation token from preview-delete
        #[arg(long)]
        confirm: String,
        /// Project key
        key: String,
    },
    /// Upsert project tasks from UTF-8 JSON on stdin
    Upsert {
        /// Explicit AI agent name
        #[arg(long)]
        agent: Option<String>,
    },
    /// Receive a SyncPacket JSON on stdin and return merged SyncPacket JSON
    Receive,
    /// Perform two-way SSH sync with the configured peer
    Sync,
    /// Run headless SSH sync loop (skips automatically when GUI is active)
    SyncDaemon(SyncDaemonArgs),
    /// Initialize ~/.agent-todos, config, data/state dirs, skill bundle, and seed/migrate board
    Init(InitArgs),
    /// Scan, list, or configure AI agent skill integrations
    Agents(AgentsArgs),
    /// View or update SSH sync peer configuration
    Pair(PairArgs),
    /// Print configuration path or resolved configuration JSON
    Config(ConfigArgs),
    /// Remove managed skill links (optionally purge ~/.agent-todos)
    Uninstall(UninstallArgs),
}

#[derive(Debug, Args)]
struct InitArgs {
    /// Enable sync-todo skill for all detected agents
    #[arg(long, conflicts_with = "no_agents")]
    all_agents: bool,
    /// Initialize without enabling any agent skills
    #[arg(long, conflicts_with = "all_agents")]
    no_agents: bool,
}

#[derive(Debug, Args)]
struct AgentsArgs {
    /// Comma-separated agent IDs to enable
    #[arg(long, value_name = "CSV", conflicts_with_all = ["all", "none", "interactive"])]
    enable: Option<String>,
    /// Enable all detected agents
    #[arg(long, conflicts_with_all = ["enable", "none", "interactive"])]
    all: bool,
    /// Disable all managed agent skills
    #[arg(long, conflicts_with_all = ["enable", "all", "interactive"])]
    none: bool,
    /// Interactively choose which detected agents to enable
    #[arg(long, conflicts_with_all = ["enable", "all", "none"])]
    interactive: bool,
    /// Output agent status as JSON
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
struct PairArgs {
    /// Remote peer in user@host format
    #[arg(conflicts_with = "clear")]
    peer: Option<String>,
    /// Clear configured sync peer
    #[arg(long, conflicts_with = "peer")]
    clear: bool,
    /// Sync interval in seconds (minimum 10)
    #[arg(long, value_name = "SEC")]
    interval: Option<u64>,
}

#[derive(Debug, Args)]
struct ConfigArgs {
    /// Print only the config.json file path
    #[arg(long)]
    path: bool,
}

#[derive(Debug, Args)]
struct SyncDaemonArgs {
    /// Run a single sync check/exchange and exit
    #[arg(long)]
    once: bool,
}

#[derive(Debug, Args)]
struct UninstallArgs {
    /// Also delete managed ~/.agent-todos files and board data
    #[arg(long)]
    purge_data: bool,
    /// Confirm --purge-data without an interactive prompt
    #[arg(short = 'y', long)]
    yes: bool,
}

fn to_json_pretty<T: serde::Serialize>(val: &T) -> Result<String, String> {
    serde_json::to_string_pretty(val).map_err(|e| format!("Failed to serialize JSON: {e}"))
}

fn read_stdin_utf8() -> Result<String, String> {
    let mut input = String::new();
    std::io::stdin()
        .read_to_string(&mut input)
        .map_err(|e| format!("Failed to read stdin: {e}"))?;
    Ok(input)
}

fn read_interactive_line() -> Result<String, String> {
    #[cfg(unix)]
    if let Ok(tty) = fs::File::open("/dev/tty") {
        use std::io::{BufRead, BufReader};
        let mut reader = BufReader::new(tty);
        let mut line = String::new();
        reader
            .read_line(&mut line)
            .map_err(|e| format!("Failed to read from /dev/tty: {e}"))?;
        return Ok(line);
    }

    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .map_err(|e| format!("Failed to read from stdin: {e}"))?;
    Ok(line)
}

fn format_agents_table(list: &[agents::AgentInfo]) -> String {
    if list.is_empty() {
        return "No agents registered.".to_string();
    }
    let mut lines = Vec::with_capacity(list.len());
    for a in list {
        let det = if a.detected { "detected" } else { "not detected" };
        let ena = if a.enabled { "enabled" } else { "disabled" };
        lines.push(format!(
            "{:<14} {:<20} [{}, {}] -> {}",
            a.id, a.name, det, ena, a.skill_dir
        ));
    }
    lines.join("\n")
}

fn valid_peer(peer: &str) -> bool {
    let re = Regex::new(r"^[A-Za-z0-9_.]+@[A-Za-z0-9_.-]+$").unwrap();
    re.is_match(peer)
}

fn handle_init(home: &std::path::Path, args: InitArgs) -> Result<Option<String>, String> {
    let mut cfg = config::ensure_initialized(home)?;
    let root = config::app_root(home);
    let data_dir = config::resolve_data_dir(home)?;

    if args.all_agents {
        let detected_ids: Vec<String> = agents::scan_agents(home, &cfg)
            .into_iter()
            .filter(|a| a.detected)
            .map(|a| a.id)
            .collect();
        let applied = agents::apply_agents(home, &mut cfg, &detected_ids)?;
        let enabled_count = applied.iter().filter(|a| a.enabled).count();
        return Ok(Some(format!(
            "Initialized {} (data: {}), enabled {enabled_count} detected agent(s).",
            root.display(),
            data_dir.display()
        )));
    }

    if args.no_agents {
        agents::apply_agents(home, &mut cfg, &[])?;
        return Ok(Some(format!(
            "Initialized {} (data: {}), no agents enabled.",
            root.display(),
            data_dir.display()
        )));
    }

    Ok(Some(format!(
        "Initialized {} (data: {})",
        root.display(),
        data_dir.display()
    )))
}

fn handle_agents(home: &std::path::Path, args: AgentsArgs) -> Result<Option<String>, String> {
    let mut cfg = config::ensure_initialized(home)?;

    let updated = if let Some(csv) = args.enable {
        let selected: Vec<String> = csv
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        Some(agents::apply_agents(home, &mut cfg, &selected)?)
    } else if args.all {
        let detected_ids: Vec<String> = agents::scan_agents(home, &cfg)
            .into_iter()
            .filter(|a| a.detected)
            .map(|a| a.id)
            .collect();
        Some(agents::apply_agents(home, &mut cfg, &detected_ids)?)
    } else if args.none {
        Some(agents::apply_agents(home, &mut cfg, &[])?)
    } else if args.interactive {
        let scanned = agents::scan_agents(home, &cfg);
        let detected: Vec<agents::AgentInfo> =
            scanned.into_iter().filter(|a| a.detected).collect();

        if detected.is_empty() {
            eprintln!("未检测到已安装的 AI 客户端，暂不接入。");
            Some(agents::apply_agents(home, &mut cfg, &[])?)
        } else {
            eprintln!("检测到以下 AI 客户端：");
            for (idx, agent) in detected.iter().enumerate() {
                let status = if agent.enabled { " [已接入]" } else { "" };
                eprintln!("[{}] {}{}", idx + 1, agent.name, status);
            }
            eprint!("输入编号（如 1,3），回车=全部已检测，0=暂不接入: ");
            let line = read_interactive_line()?;
            let trimmed = line.trim();
            let selected: Vec<String> = if trimmed.is_empty() {
                detected.iter().map(|a| a.id.clone()).collect()
            } else if trimmed == "0" {
                Vec::new()
            } else {
                let mut ids = Vec::new();
                for token in trimmed.split([',', '，']) {
                    let t = token.trim();
                    if t.is_empty() {
                        continue;
                    }
                    let num: usize = t
                        .parse()
                        .map_err(|_| format!("Invalid agent selection: {t}"))?;
                    if num == 0 || num > detected.len() {
                        return Err(format!("Selection out of range: {num}"));
                    }
                    ids.push(detected[num - 1].id.clone());
                }
                ids
            };
            Some(agents::apply_agents(home, &mut cfg, &selected)?)
        }
    } else {
        None
    };

    let list = updated.unwrap_or_else(|| agents::scan_agents(home, &cfg));
    if args.json {
        Ok(Some(to_json_pretty(&list)?))
    } else {
        Ok(Some(format_agents_table(&list)))
    }
}

fn handle_pair(home: &std::path::Path, args: PairArgs) -> Result<Option<String>, String> {
    let mut cfg = config::ensure_initialized(home)?;
    let mut changed = false;

    if args.clear {
        cfg.sync.peer.clear();
        changed = true;
    } else if let Some(peer) = args.peer {
        let trimmed = peer.trim();
        if trimmed.is_empty() || !valid_peer(trimmed) {
            return Err("Expected user@host".to_string());
        }
        cfg.sync.peer = trimmed.to_string();
        changed = true;
    }

    if let Some(sec) = args.interval {
        if sec < 10 {
            return Err("Expected sync interval >= 10 seconds".to_string());
        }
        cfg.sync.interval_sec = sec;
        changed = true;
    }

    if changed {
        config::save_config(home, &cfg)?;
    }

    let peer_display = if cfg.sync.peer.is_empty() {
        "(not configured)"
    } else {
        cfg.sync.peer.as_str()
    };
    Ok(Some(format!(
        "Sync peer: {peer_display} (interval: {}s)",
        cfg.sync.interval_sec
    )))
}

fn handle_config(home: &std::path::Path, args: ConfigArgs) -> Result<Option<String>, String> {
    let cfg = config::ensure_initialized(home)?;
    let cfg_path = config::config_path(home);
    if args.path {
        return Ok(Some(cfg_path.to_string_lossy().into_owned()));
    }
    let data_dir = config::resolve_data_dir(home)?;
    let payload = serde_json::json!({
        "path": cfg_path.to_string_lossy(),
        "data_dir": data_dir.to_string_lossy(),
        "config": cfg,
    });
    Ok(Some(to_json_pretty(&payload)?))
}

fn remove_managed_file_if_exists(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if !meta.is_dir() => fs::remove_file(path)
            .map_err(|e| format!("Failed to remove {}: {e}", path.display())),
        _ => Ok(()),
    }
}

fn handle_uninstall(home: &Path, args: UninstallArgs) -> Result<Option<String>, String> {
    let root = config::app_root(home);
    if args.purge_data {
        let is_initialized = root.join("config.json").is_file()
            || root.join("skill").join("sync-todo").join("SKILL.md").is_file();
        if !is_initialized {
            return Err(format!(
                "Refusing to purge uninitialized directory: {}",
                root.display()
            ));
        }

        let mut cfg = config::load_config(home)?;
        let data_dir = config::resolve_data_dir(home)?;

        if !args.yes {
            if !std::io::stdin().is_terminal() {
                return Err(format!(
                    "Refusing to purge {} (data: {}) in non-interactive mode; pass --yes to confirm.",
                    root.display(),
                    data_dir.display()
                ));
            }
            eprintln!(
                "Will purge managed sync-todo files from {} (data: {}).",
                root.display(),
                data_dir.display()
            );
            eprint!("Type 'yes' to confirm: ");
            let line = read_interactive_line()?;
            if !matches!(line.trim().to_ascii_lowercase().as_str(), "yes" | "y") {
                return Err("Purge cancelled.".to_string());
            }
        }

        let removed = agents::uninstall_all_skills(home, &mut cfg)?;

        let data_files = ["board.json", "board.md", ".board.lock", "archive.json"];
        for rel in data_files {
            remove_managed_file_if_exists(&data_dir.join(rel))?;
        }

        let root_files = [
            "config.json",
            "sync-status.txt",
            "todo",
            "bin/todo",
            "bin/todo.exe",
            "bin/agent-todo",
            "bin/agent-todo.exe",
            "ui/index.html",
            "skill/sync-todo/SKILL.md",
            "skill/sync-todo.md",
            "state/view.json",
            "state/last_data_dir.txt",
            "state/app.lock",
            "state/sync.lock",
        ];
        let current_exe_canon = std::env::current_exe()
            .ok()
            .and_then(|p| fs::canonicalize(p).ok());
        for rel in root_files {
            let target = root.join(rel);
            #[cfg(windows)]
            {
                if let (Some(cur), Ok(tgt)) = (&current_exe_canon, fs::canonicalize(&target)) {
                    if *cur == tgt {
                        eprintln!(
                            "sync-todo: skipped removing running executable {}; remove it manually after exit",
                            target.display()
                        );
                        continue;
                    }
                }
            }
            let _ = &current_exe_canon;
            remove_managed_file_if_exists(&target)?;
        }

        for empty_dir in [
            root.join("examples").join("atlas"),
            root.join("examples").join("sprout"),
            root.join("examples"),
            data_dir,
            root.join("data"),
            root.join("bin"),
            root.join("ui"),
            root.join("skill").join("sync-todo"),
            root.join("skill"),
            root.join("state"),
            root.clone(),
        ] {
            let _ = fs::remove_dir(&empty_dir);
        }

        return Ok(Some(format!(
            "Uninstalled {removed} skill link(s) and purged {}",
            root.display()
        )));
    }

    let mut cfg = config::load_config(home)?;
    let removed = agents::uninstall_all_skills(home, &mut cfg)?;
    Ok(Some(format!("Uninstalled {removed} skill link(s)")))
}

fn is_gui_active(root: &Path) -> bool {
    let app_lock_path = root.join("state").join("app.lock");
    if !app_lock_path.exists() {
        return false;
    }
    let Ok(file) = OpenOptions::new().read(true).write(true).open(&app_lock_path) else {
        return false;
    };
    match file.try_lock_exclusive() {
        Ok(()) => {
            let _ = file.unlock();
            false
        }
        Err(_) => true,
    }
}

fn handle_sync_daemon(home: &Path, args: SyncDaemonArgs) -> Result<Option<String>, String> {
    let cfg = config::ensure_initialized(home)?;
    let root = config::app_root(home);
    let state_dir = root.join("state");
    fs::create_dir_all(&state_dir)
        .map_err(|e| format!("Failed to create {}: {e}", state_dir.display()))?;

    let sync_lock_path = state_dir.join("sync.lock");
    let sync_lock = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(&sync_lock_path)
        .map_err(|e| format!("Failed to open {}: {e}", sync_lock_path.display()))?;
    sync_lock
        .try_lock_exclusive()
        .map_err(|_| "Another sync-daemon instance is already running.".to_string())?;

    let result = if args.once {
        if is_gui_active(&root) {
            Ok(Some("GUI is running; skipped sync.".to_string()))
        } else if cfg.sync.peer.trim().is_empty() {
            Ok(Some("No sync peer configured; skipped sync.".to_string()))
        } else {
            board::ssh_exchange(home).map(Some)
        }
    } else {
        loop {
            let current_cfg = config::load_config(home).unwrap_or_else(|_| cfg.clone());
            if !is_gui_active(&root) && !current_cfg.sync.peer.trim().is_empty() {
                if let Err(e) = board::ssh_exchange(home) {
                    eprintln!("sync-todo: sync-daemon warning: {e}");
                }
            }
            std::thread::sleep(Duration::from_secs(current_cfg.sync.interval_sec.max(10)));
        }
    };

    let _ = sync_lock.unlock();
    result
}

pub fn run_cli_from<I, T>(itr: I) -> Result<Option<String>, String>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let cli = match Cli::try_parse_from(itr) {
        Ok(c) => c,
        Err(e) => match e.kind() {
            ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => {
                return Ok(Some(e.to_string().trim_end().to_string()));
            }
            _ => {
                return Err(e.to_string().trim_end().to_string());
            }
        },
    };

    let home = config::user_home();
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));

    match cli.command {
        Commands::Show => {
            let val = board::show(&home, &cwd)?;
            Ok(Some(to_json_pretty(&val)?))
        }
        Commands::Export => {
            let path = board::export_board_markdown(&home)?;
            Ok(Some(path.to_string_lossy().into_owned()))
        }
        Commands::List => {
            let projects = board::list_projects(&home)?;
            Ok(Some(to_json_pretty(&projects)?))
        }
        Commands::ArchiveCompleted => {
            let msg = board::archive(&home, "archive-completed", None)?;
            Ok(Some(msg))
        }
        Commands::ArchiveDemos => {
            let msg = board::archive(&home, "archive-demos", None)?;
            Ok(Some(msg))
        }
        Commands::Restore { key } => {
            let msg = board::archive(&home, "restore", Some(&key))?;
            Ok(Some(msg))
        }
        Commands::RemoveDemos => {
            let msg = board::remove_examples(&home)?;
            Ok(Some(msg))
        }
        Commands::Toggle { id } => {
            let updated = board::set_done(&home, &id, None)?;
            Ok(Some(to_json_pretty(&updated)?))
        }
        Commands::SetDone { id, done } => {
            let flag = match done.as_str() {
                "0" => false,
                "1" => true,
                _ => return Err("Expected 0 or 1".to_string()),
            };
            let updated = board::set_done(&home, &id, Some(flag))?;
            Ok(Some(to_json_pretty(&updated)?))
        }
        Commands::PreviewDelete { key } => {
            let preview = board::deletion_preview(&home, &key)?;
            Ok(Some(to_json_pretty(&preview)?))
        }
        Commands::DeleteProject { confirm, key } => {
            let updated = board::delete_project(&home, &key, &confirm)?;
            Ok(Some(to_json_pretty(&updated)?))
        }
        Commands::Upsert { agent } => {
            let raw = read_stdin_utf8()?;
            let data: serde_json::Value = serde_json::from_str(&raw)
                .map_err(|e| format!("Invalid JSON input: {e}"))?;
            let identified = board::identify_agent(agent.as_deref())?;
            let msg = board::upsert(&home, &cwd, &data, Some(&identified))?;
            Ok(Some(msg))
        }
        Commands::Receive => {
            let raw = read_stdin_utf8()?;
            let packet: board::SyncPacket = serde_json::from_str(&raw)
                .map_err(|e| format!("Invalid sync packet JSON: {e}"))?;
            let response = board::receive_packet(&home, packet)?;
            let json = serde_json::to_string(&response)
                .map_err(|e| format!("Failed to serialize sync packet: {e}"))?;
            Ok(Some(json))
        }
        Commands::Sync => {
            let msg = board::ssh_exchange(&home)?;
            Ok(Some(msg))
        }
        Commands::SyncDaemon(args) => handle_sync_daemon(&home, args),
        Commands::Init(args) => handle_init(&home, args),
        Commands::Agents(args) => handle_agents(&home, args),
        Commands::Pair(args) => handle_pair(&home, args),
        Commands::Config(args) => handle_config(&home, args),
        Commands::Uninstall(args) => handle_uninstall(&home, args),
    }
}

pub fn main_entry() -> ! {
    match run_cli_from(std::env::args_os()) {
        Ok(Some(out)) => {
            println!("{out}");
            std::process::exit(0);
        }
        Ok(None) => {
            std::process::exit(0);
        }
        Err(e) => {
            eprintln!("sync-todo: {e}");
            std::process::exit(1);
        }
    }
}
