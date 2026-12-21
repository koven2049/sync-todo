use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use crate::agents;
use crate::board;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub data_dir: String,
    pub ui: UiConfig,
    pub sync: SyncConfig,
    pub skills: SkillsConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            data_dir: "~/.agent-todos/data".to_string(),
            ui: UiConfig::default(),
            sync: SyncConfig::default(),
            skills: SkillsConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub autostart: bool,
    pub always_on_top: bool,
    pub width: u32,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            autostart: true,
            always_on_top: false,
            width: 340,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncConfig {
    pub peer: String,
    pub interval_sec: u64,
    pub ssh_cmd: String,
    pub remote_todo_cmd: String,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            peer: String::new(),
            interval_sec: 30,
            ssh_cmd: "ssh".to_string(),
            remote_todo_cmd: "~/.agent-todos/bin/todo".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SkillsConfig {
    pub onboarded: bool,
    pub enabled: Vec<String>,
    pub extra_dirs: Vec<String>,
}

impl Default for SkillsConfig {
    fn default() -> Self {
        Self {
            onboarded: false,
            enabled: Vec::new(),
            extra_dirs: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewPrefs {
    pub theme: usize,
    #[serde(rename = "restoreHintDismissed")]
    pub restore_hint_dismissed: bool,
    pub x: Option<i32>,
    pub y: i32,
    pub height: Option<i32>,
    pub folded: bool,
    pub collapsed: Vec<String>,
    pub selected: String,
}

impl Default for ViewPrefs {
    fn default() -> Self {
        Self {
            theme: 0,
            restore_hint_dismissed: false,
            x: None,
            y: 48,
            height: None,
            folded: false,
            collapsed: Vec::new(),
            selected: String::new(),
        }
    }
}

/// Prefer `HOME` (for cross-platform and unit test isolation), then `USERPROFILE`.
pub fn user_home() -> PathBuf {
    if let Some(h) = std::env::var_os("HOME") {
        if !h.is_empty() {
            return PathBuf::from(h);
        }
    }
    if let Some(h) = std::env::var_os("USERPROFILE") {
        if !h.is_empty() {
            return PathBuf::from(h);
        }
    }
    PathBuf::from(".")
}

/// Prefer `AGENT_TODOS_HOME` if set and non-empty, otherwise `home.join(".agent-todos")`.
pub fn app_root(home: &Path) -> PathBuf {
    if let Some(root) = std::env::var_os("AGENT_TODOS_HOME") {
        if !root.is_empty() {
            return PathBuf::from(root);
        }
    }
    home.join(".agent-todos")
}

pub fn config_path(home: &Path) -> PathBuf {
    app_root(home).join("config.json")
}

pub fn view_prefs_path(home: &Path) -> PathBuf {
    app_root(home).join("state").join("view.json")
}

pub fn sync_status_path(home: &Path) -> PathBuf {
    app_root(home).join("sync-status.txt")
}

/// Expand `~` or `~/...` (or `~\...`) against the supplied `home`.
pub fn expand_home(raw: &str, home: &Path) -> PathBuf {
    let trimmed = raw.trim();
    if trimmed == "~" {
        return home.to_path_buf();
    }
    if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
    {
        let mut out = home.to_path_buf();
        for part in rest.split(['/', '\\']) {
            if !part.is_empty() {
                out.push(part);
            }
        }
        return out;
    }
    let p = Path::new(trimmed);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        app_root(home).join(p)
    }
}

pub fn atomic_write_file(path: &Path, content: &str) -> Result<(), String> {
    let dir = path
        .parent()
        .ok_or_else(|| format!("Invalid target path: {}", path.display()))?;
    fs::create_dir_all(dir)
        .map_err(|e| format!("Failed to create directory {}: {e}", dir.display()))?;

    let mut tmp = NamedTempFile::new_in(dir)
        .map_err(|e| format!("Failed to create temp file in {}: {e}", dir.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = tmp
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o600));
    }

    tmp.write_all(content.as_bytes())
        .map_err(|e| format!("Failed to write temp file for {}: {e}", path.display()))?;
    tmp.as_file()
        .sync_all()
        .map_err(|e| format!("Failed to fsync temp file for {}: {e}", path.display()))?;
    tmp.persist(path)
        .map_err(|e| format!("Failed to replace {}: {}", path.display(), e.error))?;
    Ok(())
}

fn has_legacy_pinned(root: &Path) -> bool {
    let legacy = root.join("pinned");
    if !legacy.is_file() {
        return false;
    }
    fs::read_to_string(&legacy)
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false)
}

fn read_legacy_sync_peer(root: &Path) -> Option<String> {
    let legacy = root.join("sync.json");
    if !legacy.is_file() {
        return None;
    }
    let raw = fs::read_to_string(&legacy).ok()?;
    let val: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let peer = val.get("peer")?.as_str()?.trim();
    if peer.is_empty() {
        None
    } else {
        Some(peer.to_string())
    }
}

pub fn load_config(home: &Path) -> Result<AppConfig, String> {
    let root = app_root(home);
    let path = root.join("config.json");
    if path.exists() {
        let raw = fs::read_to_string(&path)
            .map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
        let mut cfg: AppConfig = serde_json::from_str(&raw)
            .map_err(|e| format!("Invalid config JSON at {}: {e}", path.display()))?;
        if cfg.data_dir.trim().is_empty() {
            cfg.data_dir = AppConfig::default().data_dir;
        }
        Ok(cfg)
    } else {
        let mut cfg = AppConfig::default();
        if root != home.join(".agent-todos") {
            cfg.data_dir = root.join("data").to_string_lossy().into_owned();
        }
        if has_legacy_pinned(&root) {
            cfg.ui.always_on_top = true;
        }
        if let Some(peer) = read_legacy_sync_peer(&root) {
            cfg.sync.peer = peer;
            cfg.sync.remote_todo_cmd = "~/.agent-todos/todo".to_string();
        }
        Ok(cfg)
    }
}

pub fn save_config(home: &Path, config: &AppConfig) -> Result<(), String> {
    let path = config_path(home);
    let mut json = serde_json::to_string_pretty(config)
        .map_err(|e| format!("Failed to serialize config: {e}"))?;
    json.push('\n');
    atomic_write_file(&path, &json)
}

/// Resolve active `data_dir` with legacy compatibility:
/// - If `ROOT/config.json` exists, expand its `data_dir`.
/// - If `ROOT/config.json` does NOT exist and legacy `ROOT/board.json` exists, use `ROOT` directly.
/// - Otherwise use the default `~/.agent-todos/data`.
pub fn resolve_data_dir(home: &Path) -> Result<PathBuf, String> {
    let root = app_root(home);
    let cfg_path = root.join("config.json");
    if cfg_path.exists() {
        let cfg = load_config(home)?;
        Ok(expand_home(&cfg.data_dir, home))
    } else if root.join("board.json").exists() && !root.join("data").join("board.json").exists() {
        Ok(root)
    } else {
        if root != home.join(".agent-todos") {
            Ok(root.join("data"))
        } else {
            Ok(expand_home(&AppConfig::default().data_dir, home))
        }
    }
}

pub fn load_view_prefs(home: &Path) -> ViewPrefs {
    let root = app_root(home);
    let state_path = root.join("state").join("view.json");
    let legacy_path = root.join("view.json");
    let target = if state_path.exists() {
        Some(state_path)
    } else if legacy_path.exists() {
        Some(legacy_path)
    } else {
        None
    };

    if let Some(path) = target {
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(mut prefs) = serde_json::from_str::<ViewPrefs>(&raw) {
                if prefs.theme >= 5 {
                    prefs.theme = 0;
                }
                return prefs;
            }
        }
    }
    ViewPrefs::default()
}

pub fn save_view_prefs(home: &Path, prefs: &ViewPrefs) -> Result<(), String> {
    let path = view_prefs_path(home);
    let mut json = serde_json::to_string_pretty(prefs)
        .map_err(|e| format!("Failed to serialize view prefs: {e}"))?;
    json.push('\n');
    atomic_write_file(&path, &json)
}

fn move_file_safe(src: &Path, dst: &Path) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create directory {}: {e}", parent.display()))?;
    }
    if fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    let content =
        fs::read(src).map_err(|e| format!("Failed to read {} for migration: {e}", src.display()))?;
    let dir = dst
        .parent()
        .ok_or_else(|| format!("Invalid destination path: {}", dst.display()))?;
    let mut tmp = NamedTempFile::new_in(dir)
        .map_err(|e| format!("Failed to create temp file in {}: {e}", dir.display()))?;
    tmp.write_all(&content)
        .map_err(|e| format!("Failed to write {}: {e}", dst.display()))?;
    tmp.as_file()
        .sync_all()
        .map_err(|e| format!("Failed to sync {}: {e}", dst.display()))?;
    tmp.persist(dst)
        .map_err(|e| format!("Failed to persist {}: {}", dst.display(), e.error))?;
    let _ = fs::remove_file(src);
    Ok(())
}

/// Ensure `~/.agent-todos` directory hierarchy, `config.json`, `data/`, `state/`,
/// embedded `SKILL.md`, legacy data migration, and initial demo seed board.
pub fn ensure_initialized(home: &Path) -> Result<AppConfig, String> {
    let root = app_root(home);
    fs::create_dir_all(&root)
        .map_err(|e| format!("Failed to create {}: {e}", root.display()))?;
    fs::create_dir_all(root.join("data"))
        .map_err(|e| format!("Failed to create data dir: {e}"))?;
    fs::create_dir_all(root.join("state"))
        .map_err(|e| format!("Failed to create state dir: {e}"))?;

    let cfg_path = root.join("config.json");
    let cfg = if cfg_path.exists() {
        load_config(home)?
    } else {
        let mut cfg = AppConfig::default();
        if root != home.join(".agent-todos") {
            cfg.data_dir = root.join("data").to_string_lossy().into_owned();
        }
        if has_legacy_pinned(&root) {
            cfg.ui.always_on_top = true;
        }
        if let Some(peer) = read_legacy_sync_peer(&root) {
            cfg.sync.peer = peer;
            cfg.sync.remote_todo_cmd = "~/.agent-todos/todo".to_string();
        }
        save_config(home, &cfg)?;
        cfg
    };

    let data_dir = expand_home(&cfg.data_dir, home);
    fs::create_dir_all(&data_dir)
        .map_err(|e| format!("Failed to create {}: {e}", data_dir.display()))?;

    // Migrate legacy ROOT/view.json -> ROOT/state/view.json
    let legacy_view = root.join("view.json");
    let state_view = root.join("state").join("view.json");
    if legacy_view.is_file() && !state_view.exists() {
        move_file_safe(&legacy_view, &state_view)?;
    }

    // Write built-in skill files to ROOT/skill/...
    agents::write_skill_bundle(home)?;

    // Migrate board.json from previous data_dir / default data/ / legacy ROOT if target absent
    let target_board = data_dir.join("board.json");
    let target_md = data_dir.join("board.md");
    let last_data_dir_file = root.join("state").join("last_data_dir.txt");

    if !target_board.exists() {
        let mut candidate_dirs: Vec<PathBuf> = Vec::new();
        if let Ok(raw_last) = fs::read_to_string(&last_data_dir_file) {
            let trimmed = raw_last.trim();
            if !trimmed.is_empty() {
                candidate_dirs.push(expand_home(trimmed, home));
            }
        }
        candidate_dirs.push(root.join("data"));
        candidate_dirs.push(root.clone());

        let canon_target_dir = fs::canonicalize(&data_dir).ok();
        let mut source_dir: Option<PathBuf> = None;
        for cand in candidate_dirs {
            let cand_board = cand.join("board.json");
            if !cand_board.is_file() || cand_board == target_board {
                continue;
            }
            if let (Some(ct), Ok(cc)) = (&canon_target_dir, fs::canonicalize(&cand)) {
                if *ct == cc {
                    continue;
                }
            }
            source_dir = Some(cand);
            break;
        }

        if let Some(src_dir) = source_dir {
            let src_board = src_dir.join("board.json");
            // Validate source board before migrating so corrupted JSON is never silently clobbered.
            let raw = fs::read_to_string(&src_board)
                .map_err(|e| format!("Failed to read board {}: {e}", src_board.display()))?;
            let mut parsed: board::Board = serde_json::from_str(&raw).map_err(|e| {
                format!("Corrupted board JSON at {}: {e}", src_board.display())
            })?;
            board::validate_board(&mut parsed, home)?;

            move_file_safe(&src_board, &target_board)?;
            let src_md = src_dir.join("board.md");
            if src_md != target_md && src_md.is_file() && !target_md.exists() {
                let _ = move_file_safe(&src_md, &target_md);
            }
            if !target_md.exists() {
                atomic_write_file(&target_md, &board::export_markdown(&parsed))?;
            }
        } else {
            let seeded = board::seed_board(home);
            for p in &seeded.projects {
                let _ = fs::create_dir_all(&p.path);
            }
            let mut json = serde_json::to_string_pretty(&seeded)
                .map_err(|e| format!("Failed to serialize seed board: {e}"))?;
            json.push('\n');
            atomic_write_file(&target_board, &json)?;
            atomic_write_file(&target_md, &board::export_markdown(&seeded))?;
        }
    } else if !target_md.exists() {
        let existing = board::load_board(home)?;
        atomic_write_file(&target_md, &board::export_markdown(&existing))?;
    }

    let last_dir_value = format!("{}\n", data_dir.to_string_lossy());
    atomic_write_file(&last_data_dir_file, &last_dir_value)?;

    Ok(cfg)
}
