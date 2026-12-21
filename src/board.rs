use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{Local, SecondsFormat};
use fs2::FileExt;
use indexmap::IndexMap;
use percent_encoding::percent_decode_str;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::config::{
    app_root, atomic_write_file, load_config, resolve_data_dir, sync_status_path,
};

fn is_not_true(v: &Option<bool>) -> bool {
    *v != Some(true)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Board {
    pub updated_at: String,
    pub projects: Vec<Project>,
    #[serde(default, skip_serializing_if = "is_not_true")]
    pub demos_removed: Option<bool>,
    #[serde(
        rename = "_project_deletions",
        default,
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub project_deletions: BTreeMap<String, String>,
    #[serde(
        rename = "_deleted_generations",
        default,
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub deleted_generations: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    #[serde(default)]
    pub key: String,
    pub name: String,
    pub path: String,
    pub last_agent: String,
    pub updated_at: String,
    pub current_stage: String,
    pub stages: IndexMap<String, StageGroup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub demo: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
    #[serde(rename = "_rev", default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<String>,
    #[serde(
        rename = "_name_source",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub name_source: Option<String>,
    #[serde(
        rename = "_generation",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub generation: Option<String>,
    #[serde(
        rename = "_lineage",
        default,
        skip_serializing_if = "BTreeSet::is_empty"
    )]
    pub lineage: BTreeSet<String>,
    #[serde(
        rename = "_versions",
        default,
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub versions: BTreeMap<String, String>,
}

impl Project {
    pub fn is_archived(&self) -> bool {
        self.archived.unwrap_or(false)
    }

    pub fn is_demo(&self) -> bool {
        self.demo == Some(true)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageGroup {
    pub tasks: Vec<Task>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub direction: String,
    pub done: bool,
    #[serde(
        rename = "_versions",
        default,
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub versions: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSummary {
    pub key: String,
    pub name: String,
    pub path: String,
    pub archived: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeletePreview {
    pub key: String,
    pub name: String,
    pub total: usize,
    pub remaining: usize,
    pub token: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncPacket {
    pub board: Board,
    pub home: String,
    pub protocol: u32,
}

fn id_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[a-zA-Z0-9_-]{1,64}$").unwrap())
}

fn generation_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[0-9]{20}:[^:\s]{1,255}$").unwrap())
}

fn remote_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(?:[a-z]+://)?(?:[^/@]+@)?([^/:]+)[:/](.+)$").unwrap())
}

fn peer_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9_.]+@[A-Za-z0-9_.-]+$").unwrap())
}

pub fn host_short_name() -> &'static str {
    static HOST: OnceLock<String> = OnceLock::new();
    HOST.get_or_init(|| {
        let raw = fs::read_to_string("/etc/hostname")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                Command::new("hostname")
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            })
            .or_else(|| std::env::var("HOSTNAME").ok())
            .or_else(|| std::env::var("COMPUTERNAME").ok())
            .unwrap_or_else(|| "localhost".to_string());

        let short = raw.trim().split('.').next().unwrap_or("localhost").trim();
        let sanitized: String = short
            .chars()
            .map(|c| {
                if c == ':' || c.is_whitespace() || c.is_control() {
                    '-'
                } else {
                    c
                }
            })
            .take(255)
            .collect();
        if sanitized.is_empty() {
            "localhost".to_string()
        } else {
            sanitized
        }
    })
}

pub fn check(condition: bool, message: impl Into<String>) -> Result<(), String> {
    if condition {
        Ok(())
    } else {
        Err(message.into())
    }
}

/// Validate non-empty printable (non-control) string with Unicode char length `<= limit`.
pub fn clean(s: &str, limit: usize) -> Result<String, String> {
    let trimmed = s.trim();
    let count = trimmed.chars().count();
    let printable = trimmed.chars().all(|c| !c.is_control());
    check(
        !trimmed.is_empty() && count <= limit && printable,
        format!("Expected nonempty text, max {limit} characters"),
    )?;
    Ok(trimmed.to_string())
}

fn clean_value(v: Option<&Value>, limit: usize) -> Result<String, String> {
    let s = v
        .and_then(Value::as_str)
        .ok_or_else(|| format!("Expected nonempty text, max {limit} characters"))?;
    clean(s, limit)
}

pub fn sha256_hex(s: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(s.as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

pub fn short_hash(s: &str) -> String {
    sha256_hex(s)[..16].to_string()
}

pub fn normalize_canonical_path(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let s = path.to_string_lossy();
        if let Some(stripped) = s.strip_prefix(r"\\?\") {
            if !stripped.starts_with(r"UNC\") {
                return PathBuf::from(stripped);
            }
        }
    }
    path
}

fn canonicalize_or_keep(path: &Path) -> PathBuf {
    fs::canonicalize(path)
        .map(normalize_canonical_path)
        .unwrap_or_else(|_| path.to_path_buf())
}

fn strip_home_prefix<'a>(path: &'a Path, home: &Path) -> Option<&'a Path> {
    if let Ok(rel) = path.strip_prefix(home) {
        return Some(rel);
    }
    if let Ok(canon_home) = fs::canonicalize(home).map(normalize_canonical_path) {
        if let Ok(rel) = path.strip_prefix(&canon_home) {
            return Some(rel);
        }
    }
    None
}

/// Portable path representation: under `home`, normalize to `"~/"` with forward slashes `'/'`.
pub fn portable_path(path: &Path, home: &Path) -> String {
    if let Some(rel) = strip_home_prefix(path, home) {
        let parts: Vec<String> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        if parts.is_empty() {
            "~/.".to_string()
        } else {
            format!("~/{}", parts.join("/"))
        }
    } else {
        path.to_string_lossy().into_owned()
    }
}

fn is_any_os_absolute(p: &str) -> bool {
    if Path::new(p).is_absolute() || p.starts_with('/') || p.starts_with("\\\\") {
        return true;
    }
    let bytes = p.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
}

pub fn identify_agent(explicit: Option<&str>) -> Result<String, String> {
    let known = [
        ("claude", "Claude Code"),
        ("claude-code", "Claude Code"),
        ("codex", "Codex"),
        ("workbuddy", "WorkBuddy"),
        ("kimi", "Kimi"),
        ("qoder", "Qoder"),
        ("zcode", "ZCode"),
        ("pi", "Pi"),
        ("dsh", "DSH"),
        ("antigravity", "Antigravity"),
        ("opencode", "OpenCode"),
        ("cursor", "Cursor"),
        ("windsurf", "Windsurf"),
        ("gemini-cli", "Gemini CLI"),
    ];

    if let Some(exp) = explicit {
        if !exp.is_empty() {
            let cleaned = clean(exp, 64)?;
            let lower = cleaned.to_lowercase();
            for (k, v) in known {
                if k == lower {
                    return Ok(v.to_string());
                }
            }
            return Ok(cleaned);
        }
    }

    if std::env::var_os("CLAUDECODE").is_some() {
        return Ok("Claude Code".to_string());
    }

    let env_keys: Vec<String> = std::env::vars_os()
        .filter_map(|(k, _)| k.into_string().ok())
        .collect();
    let env_agents = [
        ("claude", "Claude Code"),
        ("codex", "Codex"),
        ("workbuddy", "WorkBuddy"),
        ("kimi", "Kimi"),
        ("qoder", "Qoder"),
        ("zcode", "ZCode"),
        ("pi", "Pi"),
        ("dsh", "DSH"),
        ("antigravity", "Antigravity"),
        ("opencode", "OpenCode"),
        ("cursor", "Cursor"),
        ("windsurf", "Windsurf"),
    ];
    for (key, label) in env_agents {
        let upper = key.to_uppercase();
        let prefix = format!("{upper}_");
        if env_keys
            .iter()
            .any(|k| k == &upper || k.starts_with(&prefix))
        {
            return Ok(label.to_string());
        }
    }
    if std::env::var_os("GEMINI_CLI").is_some() {
        return Ok("Gemini CLI".to_string());
    }

    Err("Unknown client. Specify --agent NAME.".to_string())
}

fn run_git(cwd: &Path, args: &[&str]) -> String {
    Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

/// Detect canonical project path and 16-hex-char project key from Git remote or portable path.
pub fn detect_project(cwd: &Path, home: &Path) -> (String, String) {
    let top = run_git(cwd, &["rev-parse", "--show-toplevel"]);
    let raw_path = if !top.is_empty() {
        PathBuf::from(top)
    } else {
        cwd.to_path_buf()
    };
    let resolved = canonicalize_or_keep(&raw_path);
    let remote = run_git(&resolved, &["remote", "get-url", "origin"]);

    let mut identity = portable_path(&resolved, home);
    if !remote.is_empty()
        && !remote.starts_with('/')
        && !remote.starts_with("./")
        && !remote.starts_with("../")
    {
        if let Some(caps) = remote_regex().captures(&remote) {
            let host = &caps[1];
            let repo_path = &caps[2];
            // Guard against Windows local drive letter `C:\repo` being parsed as `host:path`.
            let is_win_drive =
                host.len() == 1 && remote.as_bytes().get(1) == Some(&b':') && !remote.contains("://");
            if !is_win_drive {
                let trimmed_repo = repo_path.strip_suffix(".git").unwrap_or(repo_path);
                identity = format!("{}/{}", host.to_lowercase(), trimmed_repo);
            }
        }
    }

    (
        resolved.to_string_lossy().into_owned(),
        short_hash(&identity),
    )
}

fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let (netloc, raw_path) = if rest.starts_with('/') {
        ("", rest)
    } else {
        let idx = rest.find('/')?;
        (&rest[..idx], &rest[idx..])
    };
    if !netloc.is_empty() && !netloc.eq_ignore_ascii_case("localhost") {
        return None;
    }

    let decoded = percent_decode_str(raw_path).decode_utf8().ok()?;
    let mut path_str = decoded.as_ref();

    // Handle Windows file URIs like `file:///C:/Users/...`
    let bytes = path_str.as_bytes();
    if bytes.len() >= 3
        && bytes[0] == b'/'
        && bytes[1].is_ascii_alphabetic()
        && bytes[2] == b':'
    {
        if cfg!(windows) {
            path_str = &path_str[1..];
        }
    }

    let path = PathBuf::from(path_str);
    if !path.is_absolute() || path == Path::new("/") || path.parent().is_none() {
        return None;
    }
    Some(path)
}

/// Read unambiguous single-folder Antigravity workspace names from `~/.gemini/config/projects/*.json`.
pub fn workspace_names(home: &Path) -> BTreeMap<String, String> {
    let dir = home.join(".gemini").join("config").join("projects");
    let entries = match fs::read_dir(&dir) {
        Ok(e) => e,
        Err(_) => return BTreeMap::new(),
    };
    let canon_home = canonicalize_or_keep(home);
    let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let Some(resources) = val
            .get("projectResources")
            .and_then(|pr| pr.get("resources"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        if resources.len() != 1 {
            continue;
        }
        let res = &resources[0];
        let Some(uri_str) = res
            .get("folderUri")
            .and_then(Value::as_str)
            .or_else(|| {
                res.get("gitFolder")
                    .and_then(|g| g.get("folderUri"))
                    .and_then(Value::as_str)
            })
        else {
            continue;
        };
        let Some(folder_path) = file_uri_to_path(uri_str) else {
            continue;
        };
        if folder_path == home || folder_path == canon_home {
            continue;
        }
        let resolved = canonicalize_or_keep(&folder_path);
        if resolved == home || resolved == canon_home || resolved == Path::new("/") {
            continue;
        }
        let Some(raw_name) = val.get("name").and_then(Value::as_str) else {
            continue;
        };
        let Ok(name) = clean(raw_name, 256) else {
            continue;
        };
        found
            .entry(resolved.to_string_lossy().into_owned())
            .or_default()
            .insert(name);
    }

    found
        .into_iter()
        .filter_map(|(k, mut set)| {
            if set.len() == 1 {
                set.pop_first().map(|v| (k, v))
            } else {
                None
            }
        })
        .collect()
}

fn leaf_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            path.trim_end_matches(['/', '\\'])
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or("project")
                .to_string()
        })
}

fn display_name(
    path: &str,
    current_name: Option<&str>,
    current_source: Option<&str>,
    names: &BTreeMap<String, String>,
    data: Option<&serde_json::Map<String, Value>>,
) -> Result<(String, String), String> {
    let leaf = leaf_name(path);
    let source = current_source.unwrap_or("");
    let old = current_name.unwrap_or(&leaf);

    if let Some(map) = data {
        if map.contains_key("name") {
            return Ok((clean_value(map.get("name"), 256)?, "manual".to_string()));
        }
    }
    if source == "manual" {
        return Ok((old.to_string(), source.to_string()));
    }
    let owner = format!("antigravity:{}", host_short_name());
    if source.starts_with("antigravity:") && source != owner {
        return Ok((old.to_string(), source.to_string()));
    }
    if let Some(label) = names.get(path) {
        if old == leaf || old == label || source == owner || source == "folder" {
            return Ok((label.clone(), owner));
        }
    }
    if source.starts_with("antigravity:") {
        return Ok((old.to_string(), source.to_string()));
    }
    if let Some(map) = data {
        if map.contains_key("workspace_name") {
            return Ok((
                clean_value(map.get("workspace_name"), 256)?,
                "workspace".to_string(),
            ));
        }
    }
    let resolved_source = if !source.is_empty() {
        source.to_string()
    } else if old == leaf {
        "folder".to_string()
    } else {
        "manual".to_string()
    };
    Ok((old.to_string(), resolved_source))
}

pub fn refresh_names(board: &mut Board, home: &Path) {
    let names = workspace_names(home);
    if names.is_empty() {
        return;
    }
    for idx in 0..board.projects.len() {
        if board.projects[idx].is_demo() || board.projects[idx].is_archived() {
            continue;
        }
        let path = board.projects[idx].path.clone();
        if !names.contains_key(&path) {
            continue;
        }
        let cur_name = board.projects[idx].name.clone();
        let cur_src = board.projects[idx].name_source.clone();
        let Ok((new_name, new_source)) = display_name(
            &path,
            Some(&cur_name),
            cur_src.as_deref(),
            &names,
            None,
        ) else {
            continue;
        };
        if new_name != cur_name || cur_src.as_deref() != Some(new_source.as_str()) {
            let rev = next_revision(board);
            let p = &mut board.projects[idx];
            assign_project_name(p, new_name, &rev);
            assign_project_name_source(p, new_source, &rev);
            let now_stamp = now_short_stamp();
            p.last_agent = "Antigravity".to_string();
            p.updated_at = now_stamp;
            p.rev = Some(rev);
            board.updated_at = now_iso_seconds();
        }
    }
}

pub fn now_iso_seconds() -> String {
    Local::now().to_rfc3339_opts(SecondsFormat::Secs, false)
}

fn now_short_stamp() -> String {
    Local::now().format("%m-%d %H:%M").to_string()
}

pub fn next_revision(board: &Board) -> String {
    let mut prev: u128 = 0;
    let mut observe = |rev: &str| {
        if let Some(num_str) = rev.split(':').next() {
            if let Ok(v) = num_str.parse::<u128>() {
                if v > prev {
                    prev = v;
                }
            }
        }
    };

    for p in &board.projects {
        if let Some(r) = &p.rev {
            observe(r);
        }
        if let Some(g) = &p.generation {
            observe(g);
        }
        for g in &p.lineage {
            observe(g);
        }
        for r in p.versions.values() {
            observe(r);
        }
        for g in p.stages.values() {
            for t in &g.tasks {
                for r in t.versions.values() {
                    observe(r);
                }
            }
        }
    }
    for marker in board.project_deletions.values() {
        observe(marker);
    }
    for gens in board.deleted_generations.values() {
        for g in gens {
            observe(g);
        }
    }

    let now_ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let next = now_ns.max(prev + 1);
    format!("{next:020}:{}", host_short_name())
}

fn touch_project(board: &mut Board, project_idx: usize, agent: &str, rev: &str) {
    let now = Local::now();
    let p = &mut board.projects[project_idx];
    p.last_agent = agent.to_string();
    p.updated_at = now.format("%m-%d %H:%M").to_string();
    p.rev = Some(rev.to_string());
    board.updated_at = now.to_rfc3339_opts(SecondsFormat::Secs, false);
}

fn assign_project_name(p: &mut Project, val: String, rev: &str) {
    if p.name != val {
        p.name = val;
        p.versions.insert("name".to_string(), rev.to_string());
    }
}

fn assign_project_name_source(p: &mut Project, val: String, rev: &str) {
    if p.name_source.as_deref() != Some(val.as_str()) {
        p.name_source = Some(val);
        p.versions
            .insert("_name_source".to_string(), rev.to_string());
    }
}

fn assign_project_stage(p: &mut Project, val: String, rev: &str) {
    if p.current_stage != val {
        p.current_stage = val;
        p.versions
            .insert("current_stage".to_string(), rev.to_string());
    }
}

fn assign_project_archived(p: &mut Project, val: bool, rev: &str) {
    if p.archived != Some(val) {
        p.archived = Some(val);
        p.versions.insert("archived".to_string(), rev.to_string());
    }
}

fn assign_task_title(t: &mut Task, val: String, rev: &str) {
    if t.title != val {
        t.title = val;
        t.versions.insert("title".to_string(), rev.to_string());
    }
}

fn assign_task_direction(t: &mut Task, val: String, rev: &str) {
    if t.direction != val {
        t.direction = val;
        t.versions.insert("direction".to_string(), rev.to_string());
    }
}

fn assign_task_done(t: &mut Task, val: bool, rev: &str) {
    if t.done != val {
        t.done = val;
        t.versions.insert("done".to_string(), rev.to_string());
    }
}

pub fn validate_board(board: &mut Board, home: &Path) -> Result<(), String> {
    for (project_id, marker) in &board.project_deletions {
        check(
            id_regex().is_match(project_id) && generation_regex().is_match(marker),
            "Invalid project deletion",
        )?;
    }
    for (project_id, gens) in &board.deleted_generations {
        check(
            id_regex().is_match(project_id),
            "Invalid deleted generations key",
        )?;
        for gen in gens {
            check(
                gen.is_empty() || generation_regex().is_match(gen),
                "Invalid deleted generation entry",
            )?;
        }
    }

    let mut task_ids = BTreeSet::new();
    let mut project_ids = BTreeSet::new();
    for p in &mut board.projects {
        check(
            is_any_os_absolute(&p.path),
            "Expected an absolute project path",
        )?;
        if p.key.is_empty() {
            p.key = short_hash(&portable_path(Path::new(&p.path), home));
        }
        check(
            id_regex().is_match(&p.key) && project_ids.insert(p.key.clone()),
            "Duplicate/invalid project key",
        )?;
        if let Some(gen) = &p.generation {
            check(
                generation_regex().is_match(gen),
                "Invalid project generation",
            )?;
        }
        for gen in &p.lineage {
            check(
                gen.is_empty() || generation_regex().is_match(gen),
                "Invalid project lineage",
            )?;
        }
        clean(&p.name, 256)?;
        clean(&p.last_agent, 256)?;
        clean(&p.updated_at, 256)?;
        clean(&p.current_stage, 256)?;

        for (stage, group) in &p.stages {
            clean(stage, 64)?;
            for t in &group.tasks {
                check(
                    id_regex().is_match(&t.id) && task_ids.insert(t.id.clone()),
                    "Duplicate/invalid task ID",
                )?;
                clean(&t.title, 30)?;
                clean(&t.direction, 16)?;
            }
        }
    }
    Ok(())
}

/// Produce initial seed board matching `seed.py` (`demo-atlas` with `atlas1..4`, `demo-sprout` with `sprout1..3`).
pub fn seed_board(home: &Path) -> Board {
    let root = app_root(home);
    let now = Local::now();
    let stamp = now.format("%m-%d %H:%M").to_string();
    let updated_at = now.to_rfc3339_opts(SecondsFormat::Secs, false);

    let specs: &[(&str, &str, &str, &str, &[(&str, &str, &str, bool)])] = &[
        (
            "atlas",
            "示例 · 旅行手记",
            "Codex",
            "二阶段",
            &[
                ("一阶段", "确认游记卡片布局", "产品", true),
                ("二阶段", "补齐地图标记的空状态", "前端", false),
                ("二阶段", "接入城市搜索接口", "接口", false),
                ("三阶段", "在小屏幕上验收路线页", "测试", false),
            ],
        ),
        (
            "sprout",
            "示例 · 阳台花园",
            "Antigravity",
            "一阶段",
            &[
                ("一阶段", "整理常见香草的浇水周期", "调研", false),
                ("二阶段", "设计提醒时间选择器", "产品", false),
                ("三阶段", "修复跨时区提醒偏差", "修复", false),
            ],
        ),
    ];

    let mut projects = Vec::with_capacity(2);
    for (slug, name, agent, current_stage, tasks) in specs {
        let path = root.join("examples").join(slug);
        let mut stages: IndexMap<String, StageGroup> = IndexMap::new();
        for (i, (stage_name, title, direction, done)) in tasks.iter().enumerate() {
            stages
                .entry((*stage_name).to_string())
                .or_insert_with(|| StageGroup { tasks: Vec::new() })
                .tasks
                .append(&mut vec![Task {
                    id: format!("{slug}{}", i + 1),
                    title: (*title).to_string(),
                    direction: (*direction).to_string(),
                    done: *done,
                    versions: BTreeMap::new(),
                }]);
        }
        projects.push(Project {
            key: format!("demo-{slug}"),
            name: (*name).to_string(),
            path: path.to_string_lossy().into_owned(),
            last_agent: (*agent).to_string(),
            updated_at: stamp.clone(),
            current_stage: (*current_stage).to_string(),
            stages,
            demo: Some(true),
            archived: None,
            rev: None,
            name_source: None,
            generation: None,
            lineage: BTreeSet::new(),
            versions: BTreeMap::new(),
        });
    }

    Board {
        updated_at,
        projects,
        demos_removed: None,
        project_deletions: BTreeMap::new(),
        deleted_generations: BTreeMap::new(),
    }
}

pub fn export_markdown(board: &Board) -> String {
    let mut out = vec![
        "# 项目待办".to_string(),
        String::new(),
        board.updated_at.clone(),
    ];
    for p in &board.projects {
        if p.is_archived() {
            continue;
        }
        out.push(String::new());
        out.push(format!("## {}", p.name));
        out.push(String::new());
        out.push(format!("由 {} 更新于 {}", p.last_agent, p.updated_at));
        for (stage, group) in &p.stages {
            out.push(String::new());
            let suffix = if stage == &p.current_stage {
                " · 当前"
            } else {
                ""
            };
            out.push(format!("### {stage}{suffix}"));
            for t in &group.tasks {
                let mark = if t.done { "x" } else { " " };
                out.push(format!("- [{mark}] {} · {}", t.title, t.direction));
            }
        }
    }
    let mut text = out.join("\n");
    text.push('\n');
    text
}

pub fn atomic_write(path: &Path, content: &str) -> Result<(), String> {
    atomic_write_file(path, content)
}

pub fn load_board(home: &Path) -> Result<Board, String> {
    let data_dir = resolve_data_dir(home)?;
    let board_path = data_dir.join("board.json");
    let raw = fs::read_to_string(&board_path)
        .map_err(|e| format!("Failed to read {}: {e}", board_path.display()))?;
    let mut board: Board = serde_json::from_str(&raw)
        .map_err(|e| format!("Invalid board JSON at {}: {e}", board_path.display()))?;
    validate_board(&mut board, home)?;
    Ok(board)
}

/// Execute an operation under cross-platform exclusive file lock (`data_dir/.board.lock`).
pub fn with_locked_board<T, F>(home: &Path, force_export: bool, f: F) -> Result<T, String>
where
    F: FnOnce(&mut Board) -> Result<T, String>,
{
    let data_dir = resolve_data_dir(home)?;
    fs::create_dir_all(&data_dir)
        .map_err(|e| format!("Failed to create {}: {e}", data_dir.display()))?;
    let lock_path = data_dir.join(".board.lock");
    let lock_file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(&lock_path)
        .map_err(|e| format!("Failed to open lock file {}: {e}", lock_path.display()))?;
    lock_file
        .lock_exclusive()
        .map_err(|e| format!("Failed to acquire board lock: {e}"))?;

    let result = (|| -> Result<T, String> {
        let board_path = data_dir.join("board.json");
        let raw = fs::read_to_string(&board_path)
            .map_err(|e| format!("Failed to read {}: {e}", board_path.display()))?;
        let raw_val: Value = serde_json::from_str(&raw)
            .map_err(|e| format!("Invalid board JSON at {}: {e}", board_path.display()))?;
        let mut board: Board = serde_json::from_value(raw_val.clone())
            .map_err(|e| format!("Invalid board structure at {}: {e}", board_path.display()))?;
        validate_board(&mut board, home)?;
        let before = board.clone();
        let before_val = serde_json::to_value(&before).ok();
        let key_backfilled = before_val.as_ref() != Some(&raw_val);

        let out = f(&mut board)?;
        validate_board(&mut board, home)?;

        let changed = board != before || key_backfilled;
        if changed {
            let mut json = serde_json::to_string_pretty(&board)
                .map_err(|e| format!("Failed to serialize board: {e}"))?;
            json.push('\n');
            atomic_write_file(&board_path, &json)?;
        }

        let md_path = data_dir.join("board.md");
        let md_stale = match (fs::metadata(&md_path), fs::metadata(&board_path)) {
            (Ok(md_meta), Ok(board_meta)) => {
                match (md_meta.modified(), board_meta.modified()) {
                    (Ok(m), Ok(b)) => m < b,
                    _ => false,
                }
            }
            _ => true,
        };
        if force_export || changed || !md_path.exists() || md_stale {
            if let Err(e) = atomic_write_file(&md_path, &export_markdown(&board)) {
                if force_export {
                    return Err(e);
                }
                eprintln!(
                    "sync-todo: warning: failed to update {}: {e}",
                    md_path.display()
                );
            }
        }

        Ok(out)
    })();

    let _ = lock_file.unlock();
    result
}

/// Format list of strings identically to Python's `json.dumps([...])` (`ensure_ascii=True`, `", "` separator)
/// so deterministic task IDs match Python's `sync_helper.py` 100%.
fn py_json_dumps_list(items: &[&str]) -> String {
    let mut out = String::from("[");
    for (idx, item) in items.iter().enumerate() {
        if idx > 0 {
            out.push_str(", ");
        }
        out.push('"');
        for ch in item.chars() {
            match ch {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\x08' => out.push_str("\\b"),
                '\x0c' => out.push_str("\\f"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 || (c as u32) > 0x7e => {
                    let mut buf = [0u16; 2];
                    for unit in c.encode_utf16(&mut buf) {
                        use std::fmt::Write as _;
                        let _ = write!(&mut out, "\\u{unit:04x}");
                    }
                }
                c => out.push(c),
            }
        }
        out.push('"');
    }
    out.push(']');
    out
}

fn find_project_index(board: &Board, key: &str, path: &str) -> Option<usize> {
    board
        .projects
        .iter()
        .position(|p| p.key == key)
        .or_else(|| board.projects.iter().position(|p| p.path == path))
}

pub fn show(home: &Path, cwd: &Path) -> Result<Value, String> {
    let (path, key) = detect_project(cwd, home);
    with_locked_board(home, false, |board| {
        if let Some(idx) = find_project_index(board, &key, &path) {
            serde_json::to_value(&board.projects[idx]).map_err(|e| e.to_string())
        } else {
            let names = workspace_names(home);
            let (name, _) = display_name(&path, None, None, &names, None)?;
            Ok(serde_json::json!({
                "name": name,
                "path": path,
                "current_stage": "一阶段",
                "stages": {}
            }))
        }
    })
}

pub fn upsert(
    home: &Path,
    cwd: &Path,
    data: &Value,
    explicit_agent: Option<&str>,
) -> Result<String, String> {
    let agent = identify_agent(explicit_agent)?;
    let (path, key) = detect_project(cwd, home);

    with_locked_board(home, false, |board| {
        upsert_in_board(board, home, &path, &key, data, &agent)
    })
}

pub fn upsert_in_board(
    board: &mut Board,
    home: &Path,
    path: &str,
    key: &str,
    data: &Value,
    agent: &str,
) -> Result<String, String> {
    let map = data
        .as_object()
        .ok_or_else(|| "Expected name, workspace_name, current_stage or tasks".to_string())?;
    for k in map.keys() {
        check(
            matches!(
                k.as_str(),
                "name" | "workspace_name" | "current_stage" | "tasks"
            ),
            "Expected name, workspace_name, current_stage or tasks",
        )?;
    }

    let patches: Vec<&Value> = match map.get("tasks") {
        Some(v) => v
            .as_array()
            .ok_or_else(|| "Expected tasks array".to_string())?
            .iter()
            .collect(),
        None => Vec::new(),
    };

    let existing_idx = find_project_index(board, key, path);
    check(
        existing_idx.is_some() || !patches.is_empty(),
        "No tasks for new project",
    )?;

    let rev = next_revision(board);
    let is_new = existing_idx.is_none();
    let idx = match existing_idx {
        Some(i) => i,
        None => {
            let gen_tag = rev.clone();
            board.projects.push(Project {
                key: key.to_string(),
                name: String::new(),
                path: path.to_string(),
                last_agent: String::new(),
                updated_at: String::new(),
                current_stage: String::new(),
                stages: IndexMap::new(),
                demo: None,
                archived: None,
                rev: None,
                name_source: None,
                generation: Some(gen_tag.clone()),
                lineage: BTreeSet::from([gen_tag]),
                versions: BTreeMap::new(),
            });
            board.projects.len() - 1
        }
    };

    let old_snapshot = board.projects[idx].clone();
    let names = workspace_names(home);

    {
        let p = &mut board.projects[idx];
        p.path = path.to_string();
        let cur_name_opt = if is_new {
            None
        } else {
            Some(p.name.as_str())
        };
        let (new_name, new_source) = display_name(
            path,
            cur_name_opt,
            p.name_source.as_deref(),
            &names,
            Some(map),
        )?;
        assign_project_name(p, new_name, &rev);
        assign_project_name_source(p, new_source, &rev);

        let next_stage = if map.contains_key("current_stage") {
            clean_value(map.get("current_stage"), 64)?
        } else if !is_new && !p.current_stage.is_empty() {
            clean(&p.current_stage, 64)?
        } else {
            "一阶段".to_string()
        };
        assign_project_stage(p, next_stage, &rev);
    }

    let mut added = 0usize;
    let mut completed = 0usize;
    let mut reopened = 0usize;
    let mut seen = BTreeSet::new();

    for patch_val in patches {
        let patch = patch_val
            .as_object()
            .filter(|o| !o.is_empty())
            .ok_or_else(|| "Invalid task patch".to_string())?;
        for k in patch.keys() {
            check(
                matches!(
                    k.as_str(),
                    "id" | "stage" | "title" | "direction" | "done"
                ),
                "Invalid task patch",
            )?;
        }

        let p = &mut board.projects[idx];

        // Locate existing task by `id` or `(stage, title)`
        let hit: Option<(String, usize)> = if patch.contains_key("id") {
            let target_id = patch
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Unknown task ID in this project".to_string())?;
            let mut matches = Vec::new();
            for (sname, group) in &p.stages {
                for (t_idx, t) in group.tasks.iter().enumerate() {
                    if t.id == target_id {
                        matches.push((sname.clone(), t_idx));
                    }
                }
            }
            check(matches.len() == 1, "Unknown task ID in this project")?;
            matches.into_iter().next()
        } else {
            let title = clean_value(patch.get("title"), 30)?;
            let stage = if patch.contains_key("stage") {
                clean_value(patch.get("stage"), 64)?
            } else {
                clean(&p.current_stage, 64)?
            };
            let mut matches = Vec::new();
            if let Some(group) = p.stages.get(&stage) {
                for (t_idx, t) in group.tasks.iter().enumerate() {
                    if t.title == title {
                        matches.push((stage.clone(), t_idx));
                    }
                }
            }
            check(matches.len() <= 1, "Ambiguous task, use ID")?;
            matches.into_iter().next()
        };

        let is_existing = hit.is_some();
        let (prior_stage, mut task) = if let Some((old_stage, t_idx)) = hit {
            let t = p
                .stages
                .get(&old_stage)
                .unwrap()
                .tasks
                .get(t_idx)
                .unwrap()
                .clone();
            (Some((old_stage, t_idx)), t)
        } else {
            let title = clean_value(patch.get("title"), 30)?;
            let stage = if patch.contains_key("stage") {
                clean_value(patch.get("stage"), 64)?
            } else {
                clean(&p.current_stage, 64)?
            };
            let identity_json = if let Some(gen) = &p.generation {
                py_json_dumps_list(&[&p.key, &stage, &title, gen])
            } else {
                py_json_dumps_list(&[&p.key, &stage, &title])
            };
            let mut tid = short_hash(&identity_json)[..12].to_string();
            let id_exists = p
                .stages
                .values()
                .flat_map(|g| g.tasks.iter())
                .any(|x| x.id == tid);
            if id_exists {
                tid = short_hash(&format!("{tid}{rev}"))[..12].to_string();
            }
            added += 1;
            (
                None,
                Task {
                    id: tid,
                    title: String::new(),
                    direction: String::new(),
                    done: false,
                    versions: BTreeMap::new(),
                },
            )
        };

        check(seen.insert(task.id.clone()), "Duplicate task in this update")?;

        let dest_stage = if patch.contains_key("stage") {
            clean_value(patch.get("stage"), 64)?
        } else if let Some((ref old_s, _)) = prior_stage {
            clean(old_s, 64)?
        } else {
            clean(&p.current_stage, 64)?
        };

        if patch.contains_key("title") || !is_existing {
            let title = clean_value(patch.get("title"), 30)?;
            assign_task_title(&mut task, title, &rev);
        }
        if patch.contains_key("direction") || !is_existing {
            let direction = clean_value(patch.get("direction"), 16)?;
            assign_task_direction(&mut task, direction, &rev);
        }
        if let Some(done_val) = patch.get("done") {
            let done = done_val
                .as_bool()
                .ok_or_else(|| "Expected boolean done".to_string())?;
            if done && !task.done {
                completed += 1;
            }
            if !done && task.done {
                reopened += 1;
            }
            assign_task_done(&mut task, done, &rev);
        }

        // Move / place task into `dest_stage`
        match prior_stage {
            Some((old_stage, t_idx)) if old_stage == dest_stage => {
                p.stages.get_mut(&old_stage).unwrap().tasks[t_idx] = task;
            }
            Some((old_stage, t_idx)) => {
                p.stages.get_mut(&old_stage).unwrap().tasks.remove(t_idx);
                task.versions.insert("stage".to_string(), rev.clone());
                p.stages
                    .entry(dest_stage)
                    .or_insert_with(|| StageGroup { tasks: Vec::new() })
                    .tasks
                    .push(task);
            }
            None => {
                task.versions.insert("stage".to_string(), rev.clone());
                p.stages
                    .entry(dest_stage)
                    .or_insert_with(|| StageGroup { tasks: Vec::new() })
                    .tasks
                    .push(task);
            }
        }
    }

    if is_new || board.projects[idx] != old_snapshot {
        if board.projects[idx].is_archived() {
            assign_project_archived(&mut board.projects[idx], false, &rev);
        }
        touch_project(board, idx, agent, &rev);
    }

    let p = &board.projects[idx];
    let remaining: usize = p
        .stages
        .values()
        .flat_map(|g| g.tasks.iter())
        .filter(|t| !t.done)
        .count();

    Ok(format!(
        "{} · {}\n新增 {added} 条，勾掉 {completed} 条\n重新打开 {reopened} 条，剩余 {remaining} 条",
        p.name, p.current_stage
    ))
}

pub fn set_done(home: &Path, task_id: &str, value: Option<bool>) -> Result<Board, String> {
    with_locked_board(home, false, |board| {
        set_done_in_board(board, task_id, value)?;
        Ok(board.clone())
    })
}

pub fn set_done_in_board(
    board: &mut Board,
    task_id: &str,
    value: Option<bool>,
) -> Result<(), String> {
    let mut found: Option<(usize, String, usize)> = None;
    'outer: for (p_idx, p) in board.projects.iter().enumerate() {
        if value.is_none() && p.is_archived() {
            continue;
        }
        for (stage, group) in &p.stages {
            for (t_idx, t) in group.tasks.iter().enumerate() {
                if t.id == task_id {
                    found = Some((p_idx, stage.clone(), t_idx));
                    break 'outer;
                }
            }
        }
    }

    let Some((p_idx, stage, t_idx)) = found else {
        return Err("Task no longer available".to_string());
    };

    let current_done = board.projects[p_idx].stages[&stage].tasks[t_idx].done;
    let next_done = value.unwrap_or(!current_done);
    let reopen_archived = !next_done && board.projects[p_idx].is_archived();

    if next_done != current_done || reopen_archived {
        let rev = next_revision(board);
        let t = &mut board.projects[p_idx]
            .stages
            .get_mut(&stage)
            .unwrap()
            .tasks[t_idx];
        assign_task_done(t, next_done, &rev);
        if reopen_archived {
            assign_project_archived(&mut board.projects[p_idx], false, &rev);
        }
        touch_project(board, p_idx, "AgentTodo", &rev);
    }
    Ok(())
}

fn write_canonical_json(val: &Value, out: &mut String) {
    match val {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => {
            // serde_json::to_string leaves non-ASCII UTF-8 characters unescaped, matching Python ensure_ascii=False.
            out.push_str(&serde_json::to_string(s).unwrap());
        }
        Value::Array(arr) => {
            out.push('[');
            for (i, item) in arr.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical_json(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|(a, _), (b, _)| a.cmp(b));
            for (i, (k, v)) in entries.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(*k).unwrap());
                out.push(':');
                write_canonical_json(v, out);
            }
            out.push('}');
        }
    }
}

pub fn deletion_preview_in_board(board: &Board, key: &str) -> Result<DeletePreview, String> {
    let p = board
        .projects
        .iter()
        .find(|p| p.key == key)
        .ok_or_else(|| "Project no longer available".to_string())?;

    let mut total = 0usize;
    let mut remaining = 0usize;
    for group in p.stages.values() {
        for t in &group.tasks {
            total += 1;
            if !t.done {
                remaining += 1;
            }
        }
    }

    let val = serde_json::to_value(p).map_err(|e| e.to_string())?;
    let mut canonical = String::new();
    write_canonical_json(&val, &mut canonical);
    let token = sha256_hex(&canonical);

    Ok(DeletePreview {
        key: key.to_string(),
        name: p.name.clone(),
        total,
        remaining,
        token,
    })
}

/// Strictly read-only deletion preview (never mutates `board.json` or creates `board.md`).
pub fn deletion_preview(home: &Path, key: &str) -> Result<DeletePreview, String> {
    let board = load_board(home)?;
    deletion_preview_in_board(&board, key)
}

pub fn delete_project(home: &Path, key: &str, confirmation: &str) -> Result<Board, String> {
    with_locked_board(home, false, |board| {
        delete_project_in_board(board, key, confirmation)?;
        Ok(board.clone())
    })
}

fn project_generations(p: &Project) -> BTreeSet<String> {
    let mut gens = p.lineage.clone();
    gens.insert(p.generation.clone().unwrap_or_default());
    gens
}

pub fn delete_project_in_board(
    board: &mut Board,
    key: &str,
    confirmation: &str,
) -> Result<(), String> {
    let preview = deletion_preview_in_board(board, key)?;
    check(
        confirmation == preview.token,
        "Project changed. Confirm deletion again.",
    )?;
    let marker = next_revision(board);
    if let Some(p) = board.projects.iter().find(|p| p.key == key) {
        let gens = project_generations(p);
        board
            .deleted_generations
            .entry(key.to_string())
            .or_default()
            .extend(gens);
    }
    board
        .project_deletions
        .insert(key.to_string(), marker);
    board.projects.retain(|p| p.key != key);
    board.updated_at = now_iso_seconds();
    Ok(())
}

pub fn archive(home: &Path, action: &str, key: Option<&str>) -> Result<String, String> {
    with_locked_board(home, false, |board| archive_in_board(board, action, key))
}

pub fn archive_in_board(
    board: &mut Board,
    action: &str,
    key: Option<&str>,
) -> Result<String, String> {
    let mut count = 0usize;
    let flag = action != "restore";

    for idx in 0..board.projects.len() {
        let eligible = {
            let p = &board.projects[idx];
            if action == "restore" && key != Some(p.key.as_str()) {
                false
            } else if action == "archive-demos" && !p.is_demo() {
                false
            } else if action == "archive-completed" {
                let mut has_tasks = false;
                let mut all_done = true;
                for g in p.stages.values() {
                    for t in &g.tasks {
                        has_tasks = true;
                        if !t.done {
                            all_done = false;
                        }
                    }
                }
                has_tasks && all_done
            } else {
                true
            }
        };
        if !eligible {
            continue;
        }
        if board.projects[idx].is_archived() != flag {
            let rev = next_revision(board);
            assign_project_archived(&mut board.projects[idx], flag, &rev);
            touch_project(board, idx, "sync-todo", &rev);
            count += 1;
        }
    }

    if action == "restore" {
        check(count > 0, "No archived project with this key")?;
    }
    let verb = if action == "restore" { "恢复" } else { "归档" };
    Ok(format!("{verb} {count} 个项目"))
}

fn is_example_project(p: &Project) -> bool {
    if !p.is_demo() {
        return false;
    }
    let expected: &[&str] = match p.key.as_str() {
        "demo-atlas" => &["atlas1", "atlas2", "atlas3", "atlas4"],
        "demo-sprout" => &["sprout1", "sprout2", "sprout3"],
        _ => return false,
    };
    let expected_set: BTreeSet<&str> = expected.iter().copied().collect();
    let actual_set: BTreeSet<&str> = p
        .stages
        .values()
        .flat_map(|g| g.tasks.iter().map(|t| t.id.as_str()))
        .collect();
    actual_set == expected_set
}

pub fn remove_examples(home: &Path) -> Result<String, String> {
    with_locked_board(home, false, |board| Ok(remove_examples_in_board(board)))
}

pub fn remove_examples_in_board(board: &mut Board) -> String {
    let before = board.projects.len();
    board.projects.retain(|p| !is_example_project(p));
    let removed = before - board.projects.len();
    if board.demos_removed != Some(true) || removed > 0 {
        board.demos_removed = Some(true);
        board.updated_at = now_iso_seconds();
    }
    format!("已删除 {removed} 个示例项目")
}

pub fn list_projects(home: &Path) -> Result<Vec<ProjectSummary>, String> {
    with_locked_board(home, false, |board| {
        Ok(board
            .projects
            .iter()
            .map(|p| ProjectSummary {
                key: p.key.clone(),
                name: p.name.clone(),
                path: p.path.clone(),
                archived: p.is_archived(),
            })
            .collect())
    })
}

pub fn export_board_markdown(home: &Path) -> Result<PathBuf, String> {
    let data_dir = resolve_data_dir(home)?;
    with_locked_board(home, true, |_| Ok(data_dir.join("board.md")))
}

fn version_of(versions: &BTreeMap<String, String>, field: &str) -> String {
    versions.get(field).cloned().unwrap_or_default()
}

fn remap_project_path(remote_path: &str, source_home: &str, local_home: &Path) -> String {
    let rp = Path::new(remote_path);
    let sh = Path::new(source_home);
    if let Ok(rel) = rp.strip_prefix(sh) {
        return local_home.join(rel).to_string_lossy().into_owned();
    }
    // Cross-OS slash fallback (e.g. Windows <-> Unix sync)
    let norm_rp = remote_path.replace('\\', "/");
    let norm_sh = source_home.replace('\\', "/");
    let prefix = format!("{}/", norm_sh.trim_end_matches('/'));
    if let Some(rest) = norm_rp.strip_prefix(&prefix) {
        let mut out = local_home.to_path_buf();
        for seg in rest.split('/') {
            if !seg.is_empty() {
                out.push(seg);
            }
        }
        return out.to_string_lossy().into_owned();
    }
    remote_path.to_string()
}

fn filter_surviving_generations(
    p: &mut Project,
    merged_deleted: Option<&BTreeSet<String>>,
    peer_legacy_marker: Option<&str>,
) -> bool {
    let mut gens = project_generations(p);
    if let Some(del) = merged_deleted {
        gens.retain(|g| !del.contains(g));
    }
    if let Some(marker) = peer_legacy_marker {
        gens.retain(|g| !g.is_empty() && g.as_str() >= marker);
    }
    if gens.is_empty() {
        return false;
    }
    let non_empty: BTreeSet<String> = gens.into_iter().filter(|g| !g.is_empty()).collect();
    if !non_empty.is_empty() {
        p.generation = non_empty.iter().next_back().cloned();
        if !p.lineage.is_empty() {
            p.lineage = non_empty;
        }
    }
    true
}

fn merge_deletions(local: &mut Board, remote: &mut Board) {
    let mut merged_markers = local.project_deletions.clone();
    for (project_id, marker) in &remote.project_deletions {
        let best = match merged_markers.get(project_id) {
            Some(cur) if cur > marker => cur.clone(),
            _ => marker.clone(),
        };
        merged_markers.insert(project_id.clone(), best);
    }

    let mut merged_deleted = local.deleted_generations.clone();
    for (project_id, gens) in &remote.deleted_generations {
        merged_deleted
            .entry(project_id.clone())
            .or_default()
            .extend(gens.iter().cloned());
    }

    let local_legacy_markers: BTreeMap<String, String> = local
        .project_deletions
        .iter()
        .filter(|(k, _)| !local.deleted_generations.contains_key(*k))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let remote_legacy_markers: BTreeMap<String, String> = remote
        .project_deletions
        .iter()
        .filter(|(k, _)| !remote.deleted_generations.contains_key(*k))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();

    local.projects.retain_mut(|p| {
        let before = project_generations(p);
        let del = merged_deleted.get(&p.key);
        let peer_legacy = remote_legacy_markers.get(&p.key).map(String::as_str);
        if del.is_none() && peer_legacy.is_none() {
            return true;
        }
        let keep = filter_surviving_generations(p, del, peer_legacy);
        if let Some(marker) = peer_legacy {
            let entry = merged_deleted.entry(p.key.clone()).or_default();
            for g in before {
                if g.is_empty() || g.as_str() <= marker {
                    entry.insert(g);
                }
            }
        }
        keep
    });
    remote.projects.retain_mut(|p| {
        let before = project_generations(p);
        let del = merged_deleted.get(&p.key);
        let peer_legacy = local_legacy_markers.get(&p.key).map(String::as_str);
        if del.is_none() && peer_legacy.is_none() {
            return true;
        }
        let keep = filter_surviving_generations(p, del, peer_legacy);
        if let Some(marker) = peer_legacy {
            let entry = merged_deleted.entry(p.key.clone()).or_default();
            for g in before {
                if g.is_empty() || g.as_str() <= marker {
                    entry.insert(g);
                }
            }
        }
        keep
    });

    local.project_deletions = merged_markers;
    local.deleted_generations = merged_deleted;
}

pub fn merge_packet(local: &mut Board, mut packet: SyncPacket, home: &Path) -> Result<(), String> {
    check(packet.protocol == 1, "Unsupported sync protocol")?;
    validate_board(&mut packet.board, home)?;
    check(
        is_any_os_absolute(&packet.home),
        "Invalid source directory",
    )?;

    let mut remote = packet.board;
    merge_deletions(local, &mut remote);

    if remote.demos_removed == Some(true) || local.demos_removed == Some(true) {
        remove_examples_in_board(local);
        remote.projects.retain(|p| !is_example_project(p));
    }

    for q in remote.projects {
        let Some(p_idx) = local.projects.iter().position(|p| p.key == q.key) else {
            let mut imported = q;
            imported.path = remap_project_path(&imported.path, &packet.home, home);
            local.projects.push(imported);
            continue;
        };

        // Field-level LWW merge on project properties
        {
            let deleted_for_project = local.deleted_generations.get(&q.key);
            let p = &mut local.projects[p_idx];
            let mut union_gens = project_generations(p);
            union_gens.extend(project_generations(&q));
            if let Some(del) = deleted_for_project {
                union_gens.retain(|g| !del.contains(g));
            }
            let non_empty: BTreeSet<String> =
                union_gens.into_iter().filter(|g| !g.is_empty()).collect();
            if !non_empty.is_empty() {
                p.generation = non_empty.iter().next_back().cloned();
                p.lineage = non_empty;
            }
            if version_of(&q.versions, "name") > version_of(&p.versions, "name") {
                p.name = q.name.clone();
                p.versions
                    .insert("name".to_string(), version_of(&q.versions, "name"));
            }
            if version_of(&q.versions, "_name_source") > version_of(&p.versions, "_name_source") {
                p.name_source = q.name_source.clone();
                p.versions.insert(
                    "_name_source".to_string(),
                    version_of(&q.versions, "_name_source"),
                );
            }
            if version_of(&q.versions, "current_stage") > version_of(&p.versions, "current_stage") {
                p.current_stage = q.current_stage.clone();
                p.versions.insert(
                    "current_stage".to_string(),
                    version_of(&q.versions, "current_stage"),
                );
            }
            if version_of(&q.versions, "archived") > version_of(&p.versions, "archived") {
                p.archived = q.archived;
                p.versions
                    .insert("archived".to_string(), version_of(&q.versions, "archived"));
            }

            if q.rev.as_deref().unwrap_or("") > p.rev.as_deref().unwrap_or("") {
                p.rev = q.rev.clone();
                p.last_agent = q.last_agent.clone();
                p.updated_at = q.updated_at.clone();
            }

            // Merge tasks by task ID across stages
            for (incoming_stage, incoming_group) in &q.stages {
                for incoming in &incoming_group.tasks {
                    let existing_pos = p.stages.iter().find_map(|(s, g)| {
                        g.tasks
                            .iter()
                            .position(|t| t.id == incoming.id)
                            .map(|idx| (s.clone(), idx))
                    });

                    let Some((old_stage, t_idx)) = existing_pos else {
                        p.stages
                            .entry(incoming_stage.clone())
                            .or_insert_with(|| StageGroup { tasks: Vec::new() })
                            .tasks
                            .push(incoming.clone());
                        continue;
                    };

                    {
                        let t = &mut p.stages.get_mut(&old_stage).unwrap().tasks[t_idx];
                        if version_of(&incoming.versions, "title")
                            > version_of(&t.versions, "title")
                        {
                            t.title = incoming.title.clone();
                            t.versions.insert(
                                "title".to_string(),
                                version_of(&incoming.versions, "title"),
                            );
                        }
                        if version_of(&incoming.versions, "direction")
                            > version_of(&t.versions, "direction")
                        {
                            t.direction = incoming.direction.clone();
                            t.versions.insert(
                                "direction".to_string(),
                                version_of(&incoming.versions, "direction"),
                            );
                        }
                        if version_of(&incoming.versions, "done") > version_of(&t.versions, "done")
                        {
                            t.done = incoming.done;
                            t.versions.insert(
                                "done".to_string(),
                                version_of(&incoming.versions, "done"),
                            );
                        }
                    }

                    let incoming_stage_rev = version_of(&incoming.versions, "stage");
                    let local_stage_rev =
                        version_of(&p.stages[&old_stage].tasks[t_idx].versions, "stage");
                    if incoming_stage_rev > local_stage_rev {
                        if old_stage != *incoming_stage {
                            let mut moved =
                                p.stages.get_mut(&old_stage).unwrap().tasks.remove(t_idx);
                            moved
                                .versions
                                .insert("stage".to_string(), incoming_stage_rev);
                            p.stages
                                .entry(incoming_stage.clone())
                                .or_insert_with(|| StageGroup { tasks: Vec::new() })
                                .tasks
                                .push(moved);
                        } else {
                            p.stages.get_mut(&old_stage).unwrap().tasks[t_idx]
                                .versions
                                .insert("stage".to_string(), incoming_stage_rev);
                        }
                    }
                }
            }
        }

        // Reopen non-demo archived project if any task is incomplete after merge
        let should_unarchive = {
            let p = &local.projects[p_idx];
            p.is_archived()
                && !p.is_demo()
                && p.stages
                    .values()
                    .flat_map(|g| g.tasks.iter())
                    .any(|t| !t.done)
        };
        if should_unarchive {
            let rev = next_revision(local);
            assign_project_archived(&mut local.projects[p_idx], false, &rev);
            touch_project(local, p_idx, "sync-todo", &rev);
        }
    }

    if remote.updated_at > local.updated_at {
        local.updated_at = remote.updated_at;
    }
    Ok(())
}

pub fn receive_packet(home: &Path, packet: SyncPacket) -> Result<SyncPacket, String> {
    with_locked_board(home, false, |board| {
        merge_packet(board, packet, home)?;
        refresh_names(board, home);
        Ok(SyncPacket {
            board: board.clone(),
            home: home.to_string_lossy().into_owned(),
            protocol: 1,
        })
    })
}

/// Two-way field-level SSH sync without holding the local file lock across the network call.
pub fn ssh_exchange(home: &Path) -> Result<String, String> {
    let status_file = sync_status_path(home);
    let outcome = (|| -> Result<String, String> {
        let cfg = load_config(home)?;
        let peer = cfg.sync.peer.trim().to_string();
        check(
            !peer.is_empty() && peer_regex().is_match(&peer),
            "Expected user@host",
        )?;

        let payload = with_locked_board(home, false, |board| {
            refresh_names(board, home);
            let pkt = SyncPacket {
                board: board.clone(),
                home: home.to_string_lossy().into_owned(),
                protocol: 1,
            };
            serde_json::to_string(&pkt).map_err(|e| e.to_string())
        })?;

        let ssh_cmd = if cfg.sync.ssh_cmd.trim().is_empty() {
            "ssh"
        } else {
            cfg.sync.ssh_cmd.trim()
        };
        let remote_todo = if cfg.sync.remote_todo_cmd.trim().is_empty() {
            "~/.agent-todos/bin/todo"
        } else {
            cfg.sync.remote_todo_cmd.trim()
        };
        let remote_arg = format!("{remote_todo} receive");

        let mut child = Command::new(ssh_cmd)
            .args([
                "-T",
                "-oBatchMode=yes",
                "-oConnectTimeout=5",
                &peer,
                &remote_arg,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Failed to invoke {ssh_cmd}: {e}"))?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(payload.as_bytes())
                .map_err(|e| format!("Failed to send sync packet: {e}"))?;
        }

        let output = child
            .wait_with_output()
            .map_err(|e| format!("SSH wait failed: {e}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            let msg: String = stderr.chars().take(300).collect();
            return Err(if msg.is_empty() {
                "SSH exchange failed".to_string()
            } else {
                msg
            });
        }

        let response: SyncPacket = serde_json::from_slice(&output.stdout)
            .map_err(|e| format!("Invalid remote sync response: {e}"))?;

        with_locked_board(home, false, |board| {
            merge_packet(board, response, home)
        })?;

        Ok(format!("Synced {peer}"))
    })();

    match outcome {
        Ok(msg) => {
            if status_file.exists() {
                let _ = fs::remove_file(&status_file);
            }
            Ok(msg)
        }
        Err(err) => {
            let short_err: String = err.chars().take(300).collect();
            let _ = atomic_write_file(
                &status_file,
                &format!("{} FAILED {}\n", now_iso_seconds(), short_err),
            );
            Err(err)
        }
    }
}
