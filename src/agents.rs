use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::{app_root, atomic_write_file, expand_home, save_config, AppConfig};

pub const EMBEDDED_SKILL_MD: &str = include_str!("../skill/sync-todo/SKILL.md");

const MANAGED_DIR_MARKER: &str = ".managed-by-agent-todo";
const MANAGED_FILE_COMMENT: &str = "<!-- managed-by-agent-todo -->";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentInfo {
    pub id: String,
    pub name: String,
    pub detected: bool,
    pub enabled: bool,
    pub skill_dir: String,
}

struct AgentSpec {
    id: &'static str,
    name: &'static str,
    detect_dirs: &'static [&'static str],
    /// `(detect_dir_optional, relative_skill_dir)`. If `detect_dir_optional` is `Some(d)`,
    /// mount when `d` exists (or fall back to the first entry if none exist when explicitly selected).
    skill_mounts: &'static [(Option<&'static str>, &'static str)],
    command_mounts: &'static [&'static str],
}

const REGISTRY: &[AgentSpec] = &[
    AgentSpec {
        id: "claude-code",
        name: "Claude Code",
        detect_dirs: &[".claude"],
        skill_mounts: &[(None, ".claude/skills/sync-todo")],
        command_mounts: &[],
    },
    AgentSpec {
        id: "codex",
        name: "Codex",
        detect_dirs: &[".codex"],
        skill_mounts: &[(None, ".codex/skills/sync-todo")],
        command_mounts: &[],
    },
    AgentSpec {
        id: "antigravity",
        name: "Antigravity",
        detect_dirs: &[
            ".gemini/antigravity",
            ".gemini/antigravity-cli",
            ".gemini/config",
        ],
        skill_mounts: &[
            (Some(".gemini/config"), ".gemini/config/skills/sync-todo"),
            (
                Some(".gemini/antigravity"),
                ".gemini/antigravity/skills/sync-todo",
            ),
            (
                Some(".gemini/antigravity-cli"),
                ".gemini/antigravity-cli/skills/sync-todo",
            ),
        ],
        command_mounts: &[],
    },
    AgentSpec {
        id: "gemini-cli",
        name: "Gemini CLI",
        detect_dirs: &[
            ".gemini/settings.json",
            ".gemini/skills",
            ".gemini/GEMINI.md",
            ".gemini/oauth_creds.json",
        ],
        skill_mounts: &[(None, ".gemini/skills/sync-todo")],
        command_mounts: &[],
    },
    AgentSpec {
        id: "cursor",
        name: "Cursor",
        detect_dirs: &[".cursor"],
        skill_mounts: &[(None, ".cursor/skills/sync-todo")],
        command_mounts: &[],
    },
    AgentSpec {
        id: "windsurf",
        name: "Windsurf",
        detect_dirs: &[".codeium/windsurf"],
        skill_mounts: &[(None, ".codeium/windsurf/skills/sync-todo")],
        command_mounts: &[],
    },
    AgentSpec {
        id: "opencode",
        name: "OpenCode",
        detect_dirs: &[".config/opencode"],
        skill_mounts: &[(None, ".config/opencode/skills/sync-todo")],
        command_mounts: &[".config/opencode/commands/sync-todo.md"],
    },
    AgentSpec {
        id: "kimi",
        name: "Kimi Code",
        detect_dirs: &[".kimi", ".kimi-code"],
        skill_mounts: &[
            (Some(".kimi"), ".kimi/skills/sync-todo"),
            (Some(".kimi-code"), ".kimi-code/skills/sync-todo"),
        ],
        command_mounts: &[],
    },
    AgentSpec {
        id: "workbuddy",
        name: "WorkBuddy",
        detect_dirs: &[".workbuddy"],
        skill_mounts: &[(None, ".workbuddy/skills/sync-todo")],
        command_mounts: &[],
    },
    AgentSpec {
        id: "qoder",
        name: "Qoder",
        detect_dirs: &[".qoder", ".qoder-cn"],
        skill_mounts: &[
            (Some(".qoder"), ".qoder/skills/sync-todo"),
            (Some(".qoder-cn"), ".qoder-cn/skills/sync-todo"),
        ],
        command_mounts: &[],
    },
    AgentSpec {
        id: "zcode",
        name: "ZCode",
        detect_dirs: &[".zcode"],
        skill_mounts: &[(None, ".zcode/skills/sync-todo")],
        command_mounts: &[".zcode/commands/sync-todo.md"],
    },
    AgentSpec {
        id: "pi",
        name: "Pi",
        detect_dirs: &[".pi/agent"],
        skill_mounts: &[(None, ".pi/agent/skills/sync-todo")],
        command_mounts: &[".pi/agent/prompts/sync-todo.md"],
    },
    AgentSpec {
        id: "dsh",
        name: "DSH",
        detect_dirs: &[".dsh"],
        skill_mounts: &[(None, ".dsh/skills/sync-todo")],
        command_mounts: &[],
    },
    AgentSpec {
        id: "agents-shared",
        name: "通用 Agents (.agents)",
        detect_dirs: &[".agents"],
        skill_mounts: &[(None, ".agents/skills/sync-todo")],
        command_mounts: &[],
    },
];

pub fn known_agent_ids() -> Vec<&'static str> {
    REGISTRY.iter().map(|s| s.id).collect()
}

fn command_prompt_content(home: &Path) -> String {
    let root = app_root(home);
    let skill_path = if root != home.join(".agent-todos") {
        root.join("skill")
            .join("sync-todo")
            .join("SKILL.md")
            .to_string_lossy()
            .into_owned()
    } else {
        "~/.agent-todos/skill/sync-todo/SKILL.md".to_string()
    };
    format!(
        "---\ndescription: 同步本次会话进度到桌面待办\n---\n\n读取并执行 {skill_path}，同步当前项目进度。\n{MANAGED_FILE_COMMENT}\n"
    )
}

fn render_skill_md(home: &Path) -> String {
    let root = app_root(home);
    if root == home.join(".agent-todos") {
        return EMBEDDED_SKILL_MD.to_string();
    }
    let root_str = root.to_string_lossy();
    let unix_todo = root.join("bin").join("todo").to_string_lossy().into_owned();
    let win_todo = root
        .join("bin")
        .join("todo.exe")
        .to_string_lossy()
        .into_owned();
    EMBEDDED_SKILL_MD
        .replace("${AGENT_TODOS_HOME:-$HOME/.agent-todos}/bin/todo", &unix_todo)
        .replace("$HOME/.agent-todos/bin/todo", &unix_todo)
        .replace(
            r#"if ($env:AGENT_TODOS_HOME) { "$env:AGENT_TODOS_HOME\bin\todo.exe" } else { "$env:USERPROFILE\.agent-todos\bin\todo.exe" }"#,
            &format!("\"{win_todo}\""),
        )
        .replace(r"$env:USERPROFILE\.agent-todos\bin\todo.exe", &win_todo)
        .replace("$HOME/.agent-todos", &root_str)
        .replace(r"$env:USERPROFILE\.agent-todos", &root_str)
        .replace("~/.agent-todos", &root_str)
}

/// Write `ROOT/skill/sync-todo/SKILL.md` and `ROOT/skill/sync-todo.md` command recipe.
pub fn write_skill_bundle(home: &Path) -> Result<PathBuf, String> {
    let root = app_root(home);
    let skill_dir = root.join("skill").join("sync-todo");
    fs::create_dir_all(&skill_dir)
        .map_err(|e| format!("Failed to create {}: {e}", skill_dir.display()))?;

    atomic_write_file(&skill_dir.join("SKILL.md"), &render_skill_md(home))?;
    atomic_write_file(
        &root.join("skill").join("sync-todo.md"),
        &command_prompt_content(home),
    )?;
    Ok(skill_dir)
}

fn active_mount_paths(home: &Path, spec: &AgentSpec) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for (cond, rel) in spec.skill_mounts {
        match cond {
            None => paths.push(home.join(rel)),
            Some(detect) => {
                if home.join(detect).exists() {
                    paths.push(home.join(rel));
                }
            }
        }
    }
    if paths.is_empty() {
        // Fallback to first mount path when force-enabling an undetected multi-dir agent (like kimi / qoder)
        if let Some((_, first_rel)) = spec.skill_mounts.first() {
            paths.push(home.join(first_rel));
        }
    }
    paths
}

fn all_candidate_mount_paths(home: &Path, spec: &AgentSpec) -> Vec<PathBuf> {
    spec.skill_mounts
        .iter()
        .map(|(_, rel)| home.join(rel))
        .collect()
}

fn primary_skill_dir_display(home: &Path, spec: &AgentSpec) -> String {
    for (_, rel) in spec.skill_mounts {
        let p = home.join(rel);
        if p.exists() || fs::symlink_metadata(&p).is_ok() {
            return p.to_string_lossy().into_owned();
        }
    }
    let active = active_mount_paths(home, spec);
    active
        .first()
        .cloned()
        .unwrap_or_else(|| home.join(spec.skill_mounts[0].1))
        .to_string_lossy()
        .into_owned()
}

fn resolve_link_target(link_path: &Path, raw_target: &Path) -> PathBuf {
    if raw_target.is_absolute() {
        raw_target.to_path_buf()
    } else if let Some(parent) = link_path.parent() {
        parent.join(raw_target)
    } else {
        raw_target.to_path_buf()
    }
}

fn path_points_into_root(resolved_target: &Path, root: &Path) -> bool {
    if resolved_target.starts_with(root) {
        return true;
    }
    if let (Ok(canon_t), Ok(canon_r)) = (fs::canonicalize(resolved_target), fs::canonicalize(root))
    {
        if canon_t.starts_with(&canon_r) {
            return true;
        }
    }
    false
}

/// Returns `true` ONLY if `target` is a symlink/junction pointing into `ROOT`,
/// or a fallback directory marked with non-symlink `.managed-by-agent-todo`
/// whose entries are strictly a subset of `{"SKILL.md", ".managed-by-agent-todo"}`.
fn is_managed_skill_dir(target: &Path, root: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(target) else {
        return false;
    };
    if meta.file_type().is_symlink() {
        if let Ok(link_to) = fs::read_link(target) {
            let resolved = resolve_link_target(target, &link_to);
            return path_points_into_root(&resolved, root);
        }
        return false;
    }
    // On Windows, NTFS directory junctions also respond to `fs::read_link`.
    if let Ok(link_to) = fs::read_link(target) {
        let resolved = resolve_link_target(target, &link_to);
        return path_points_into_root(&resolved, root);
    }
    if meta.is_dir() {
        let marker = target.join(MANAGED_DIR_MARKER);
        let Ok(m_meta) = fs::symlink_metadata(&marker) else {
            return false;
        };
        if !m_meta.is_file() || m_meta.file_type().is_symlink() {
            return false;
        }
        let Ok(entries) = fs::read_dir(target) else {
            return false;
        };
        for entry_res in entries {
            let Ok(entry) = entry_res else {
                return false;
            };
            let name = entry.file_name();
            let Some(name_str) = name.to_str() else {
                return false;
            };
            if name_str != "SKILL.md" && name_str != MANAGED_DIR_MARKER {
                return false;
            }
            let Ok(e_meta) = fs::symlink_metadata(entry.path()) else {
                return false;
            };
            if e_meta.is_dir() {
                return false;
            }
        }
        return true;
    }
    false
}

fn is_managed_command_file(target: &Path, root: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(target) else {
        return false;
    };
    if meta.file_type().is_symlink() {
        if let Ok(link_to) = fs::read_link(target) {
            let resolved = resolve_link_target(target, &link_to);
            return path_points_into_root(&resolved, root);
        }
        return false;
    }
    if meta.is_file() {
        if let Ok(content) = fs::read_to_string(target) {
            return content.contains(MANAGED_FILE_COMMENT);
        }
    }
    false
}

fn remove_link_or_junction(target: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        // On Windows, directory junctions are removed via `remove_dir`.
        if fs::remove_dir(target).is_ok() {
            return Ok(());
        }
    }
    fs::remove_file(target)
        .or_else(|_| fs::remove_dir(target))
        .map_err(|e| format!("Failed to remove link {}: {e}", target.display()))
}

fn unmount_skill_dir_if_managed(target: &Path, root: &Path) -> Result<bool, String> {
    let Ok(meta) = fs::symlink_metadata(target) else {
        return Ok(false);
    };
    if !is_managed_skill_dir(target, root) {
        // User-owned file or directory — NEVER delete!
        return Ok(false);
    }
    if meta.file_type().is_symlink() || fs::read_link(target).is_ok() {
        remove_link_or_junction(target)?;
        return Ok(true);
    }
    if meta.is_dir() {
        for file_name in ["SKILL.md", MANAGED_DIR_MARKER] {
            let p = target.join(file_name);
            if let Ok(f_meta) = fs::symlink_metadata(&p) {
                if !f_meta.is_dir() {
                    fs::remove_file(&p).map_err(|e| {
                        format!("Failed to remove managed file {}: {e}", p.display())
                    })?;
                }
            }
        }
        fs::remove_dir(target)
            .map_err(|e| format!("Failed to remove managed dir {}: {e}", target.display()))?;
        return Ok(true);
    }
    Ok(false)
}

fn unmount_command_file_if_managed(target: &Path, root: &Path) -> Result<bool, String> {
    if fs::symlink_metadata(target).is_err() {
        return Ok(false);
    }
    if !is_managed_command_file(target, root) {
        return Ok(false);
    }
    fs::remove_file(target)
        .map_err(|e| format!("Failed to remove managed command {}: {e}", target.display()))?;
    Ok(true)
}

fn mount_skill_dir(source_dir: &Path, target: &Path, root: &Path) -> Result<(), String> {
    if fs::symlink_metadata(target).is_ok() {
        if is_managed_skill_dir(target, root) {
            unmount_skill_dir_if_managed(target, root)?;
        } else {
            return Err(format!(
                "Refusing to overwrite user-owned skill path: {}",
                target.display()
            ));
        }
    }

    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create {}: {e}", parent.display()))?;
    }

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(source_dir, target).map_err(|e| {
            format!(
                "Failed to symlink {} -> {}: {e}",
                target.display(),
                source_dir.display()
            )
        })?;
        Ok(())
    }

    #[cfg(windows)]
    {
        use std::process::Command;
        let junction_ok = Command::new("cmd")
            .args([
                "/c",
                "mklink",
                "/J",
                &target.to_string_lossy(),
                &source_dir.to_string_lossy(),
            ])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);

        if junction_ok && target.join("SKILL.md").is_file() {
            return Ok(());
        }
        let _ = fs::remove_dir(target);
        fs::create_dir_all(target)
            .map_err(|e| format!("Failed to create {}: {e}", target.display()))?;
        let skill_content = fs::read_to_string(source_dir.join("SKILL.md"))
            .unwrap_or_else(|_| EMBEDDED_SKILL_MD.to_string());
        atomic_write_file(&target.join("SKILL.md"), &skill_content)?;
        atomic_write_file(&target.join(MANAGED_DIR_MARKER), "agent-todo\n")?;
        Ok(())
    }
}

fn mount_command_file(source_file: &Path, target: &Path, root: &Path) -> Result<(), String> {
    if fs::symlink_metadata(target).is_ok() {
        if is_managed_command_file(target, root) {
            unmount_command_file_if_managed(target, root)?;
        } else {
            return Err(format!(
                "Refusing to overwrite user-owned command file: {}",
                target.display()
            ));
        }
    }

    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create {}: {e}", parent.display()))?;
    }

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(source_file, target).map_err(|e| {
            format!(
                "Failed to symlink {} -> {}: {e}",
                target.display(),
                source_file.display()
            )
        })?;
        Ok(())
    }

    #[cfg(windows)]
    {
        let content = fs::read_to_string(source_file)
            .map_err(|e| format!("Failed to read {}: {e}", source_file.display()))?;
        atomic_write_file(target, &content)?;
        Ok(())
    }
}

fn is_agent_mounted(home: &Path, root: &Path, spec: &AgentSpec) -> bool {
    all_candidate_mount_paths(home, spec)
        .iter()
        .any(|p| is_managed_skill_dir(p, root) && p.join("SKILL.md").is_file())
}

/// Scan the user's home directory for installed AI coding agents and current skill mount state.
pub fn scan_agents(home: &Path, config: &AppConfig) -> Vec<AgentInfo> {
    let root = app_root(home);
    let enabled_set: BTreeSet<&str> = config.skills.enabled.iter().map(String::as_str).collect();

    REGISTRY
        .iter()
        .map(|spec| {
            let detected = spec.detect_dirs.iter().any(|d| home.join(d).exists());
            let mounted = is_agent_mounted(home, &root, spec);
            let enabled = mounted || (!config.skills.onboarded && enabled_set.contains(spec.id));
            AgentInfo {
                id: spec.id.to_string(),
                name: spec.name.to_string(),
                detected,
                enabled,
                skill_dir: primary_skill_dir_display(home, spec),
            }
        })
        .collect()
}

enum PriorSkillState {
    Absent,
    Link(PathBuf),
    CopyDir {
        skill_md: Option<String>,
        marker: String,
    },
}

enum PriorCmdState {
    Absent,
    Link(PathBuf),
    ManagedFile(String),
}

enum RollbackEntry {
    Skill {
        target: PathBuf,
        prior: PriorSkillState,
    },
    Command {
        target: PathBuf,
        prior: PriorCmdState,
    },
}

fn snapshot_skill_state(target: &Path, root: &Path) -> PriorSkillState {
    let Ok(meta) = fs::symlink_metadata(target) else {
        return PriorSkillState::Absent;
    };
    if meta.file_type().is_symlink() || fs::read_link(target).is_ok() {
        if let Ok(link_to) = fs::read_link(target) {
            return PriorSkillState::Link(link_to);
        }
    }
    if meta.is_dir() && is_managed_skill_dir(target, root) {
        let skill_md = fs::read_to_string(target.join("SKILL.md")).ok();
        let marker = fs::read_to_string(target.join(MANAGED_DIR_MARKER))
            .unwrap_or_else(|_| "agent-todo\n".to_string());
        return PriorSkillState::CopyDir { skill_md, marker };
    }
    PriorSkillState::Absent
}

fn snapshot_cmd_state(target: &Path) -> PriorCmdState {
    let Ok(meta) = fs::symlink_metadata(target) else {
        return PriorCmdState::Absent;
    };
    if meta.file_type().is_symlink() {
        if let Ok(link_to) = fs::read_link(target) {
            return PriorCmdState::Link(link_to);
        }
    }
    if meta.is_file() {
        if let Ok(content) = fs::read_to_string(target) {
            return PriorCmdState::ManagedFile(content);
        }
    }
    PriorCmdState::Absent
}

fn restore_skill_state(target: &Path, prior: PriorSkillState, root: &Path) {
    let _ = unmount_skill_dir_if_managed(target, root);
    match prior {
        PriorSkillState::Absent => {}
        PriorSkillState::Link(link_to) => {
            if let Some(parent) = target.parent() {
                let _ = fs::create_dir_all(parent);
            }
            #[cfg(unix)]
            {
                let _ = std::os::unix::fs::symlink(&link_to, target);
            }
            #[cfg(windows)]
            {
                let resolved = resolve_link_target(target, &link_to);
                let _ = mount_skill_dir(&resolved, target, root);
            }
        }
        PriorSkillState::CopyDir { skill_md, marker } => {
            if fs::create_dir_all(target).is_ok() {
                if let Some(md) = skill_md {
                    let _ = atomic_write_file(&target.join("SKILL.md"), &md);
                }
                let _ = atomic_write_file(&target.join(MANAGED_DIR_MARKER), &marker);
            }
        }
    }
}

fn restore_cmd_state(target: &Path, prior: PriorCmdState, root: &Path) {
    let _ = unmount_command_file_if_managed(target, root);
    match prior {
        PriorCmdState::Absent => {}
        PriorCmdState::Link(link_to) => {
            if let Some(parent) = target.parent() {
                let _ = fs::create_dir_all(parent);
            }
            #[cfg(unix)]
            {
                let _ = std::os::unix::fs::symlink(&link_to, target);
            }
            #[cfg(windows)]
            {
                let resolved = resolve_link_target(target, &link_to);
                let _ = mount_command_file(&resolved, target, root);
            }
        }
        PriorCmdState::ManagedFile(content) => {
            let _ = atomic_write_file(target, &content);
        }
    }
}

fn rollback_changes(entries: Vec<RollbackEntry>, root: &Path) {
    for entry in entries.into_iter().rev() {
        match entry {
            RollbackEntry::Skill { target, prior } => restore_skill_state(&target, prior, root),
            RollbackEntry::Command { target, prior } => restore_cmd_state(&target, prior, root),
        }
    }
}

/// Mount skills to `selected_ids` and safely unmount managed links from unselected agents.
pub fn apply_agents(
    home: &Path,
    config: &mut AppConfig,
    selected_ids: &[String],
) -> Result<Vec<AgentInfo>, String> {
    let root = app_root(home);

    let mut requested = BTreeSet::new();
    for raw_id in selected_ids {
        let trimmed = raw_id.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !REGISTRY.iter().any(|s| s.id == trimmed) {
            return Err(format!("Unknown agent ID: {trimmed}"));
        }
        requested.insert(trimmed.to_string());
    }

    let mut skill_mounts: Vec<PathBuf> = Vec::new();
    let mut skill_unmounts: Vec<PathBuf> = Vec::new();
    let mut cmd_mounts: Vec<PathBuf> = Vec::new();
    let mut cmd_unmounts: Vec<PathBuf> = Vec::new();

    for spec in REGISTRY {
        if requested.contains(spec.id) {
            let targets = active_mount_paths(home, spec);
            for candidate in all_candidate_mount_paths(home, spec) {
                if !targets.contains(&candidate) {
                    skill_unmounts.push(candidate);
                }
            }
            skill_mounts.extend(targets);
            for cmd_rel in spec.command_mounts {
                cmd_mounts.push(home.join(cmd_rel));
            }
        } else {
            skill_unmounts.extend(all_candidate_mount_paths(home, spec));
            for cmd_rel in spec.command_mounts {
                cmd_unmounts.push(home.join(cmd_rel));
            }
        }
    }

    // Also plan any user-configured extra_dirs
    for extra in &config.skills.extra_dirs {
        if extra.trim().is_empty() {
            continue;
        }
        let base = expand_home(extra, home);
        let target = if base.file_name().and_then(|n| n.to_str()) == Some("sync-todo") {
            base
        } else {
            base.join("sync-todo")
        };
        if requested.is_empty() {
            skill_unmounts.push(target);
        } else {
            skill_mounts.push(target);
        }
    }

    // Preflight validation BEFORE modifying any path on disk.
    for target in &skill_mounts {
        if fs::symlink_metadata(target).is_ok() && !is_managed_skill_dir(target, &root) {
            return Err(format!(
                "Refusing to overwrite user-owned skill path: {}",
                target.display()
            ));
        }
    }
    for target in &cmd_mounts {
        if fs::symlink_metadata(target).is_ok() && !is_managed_command_file(target, &root) {
            return Err(format!(
                "Refusing to overwrite user-owned command file: {}",
                target.display()
            ));
        }
    }

    let source_skill_dir = write_skill_bundle(home)?;
    let source_cmd_file = root.join("skill").join("sync-todo.md");

    let mut rollback: Vec<RollbackEntry> = Vec::new();
    let apply_res = (|| -> Result<(), String> {
        for target in skill_unmounts {
            if fs::symlink_metadata(&target).is_ok() && is_managed_skill_dir(&target, &root) {
                let prior = snapshot_skill_state(&target, &root);
                unmount_skill_dir_if_managed(&target, &root)?;
                rollback.push(RollbackEntry::Skill { target, prior });
            }
        }
        for target in cmd_unmounts {
            if fs::symlink_metadata(&target).is_ok() && is_managed_command_file(&target, &root) {
                let prior = snapshot_cmd_state(&target);
                unmount_command_file_if_managed(&target, &root)?;
                rollback.push(RollbackEntry::Command { target, prior });
            }
        }
        for target in skill_mounts {
            let prior = snapshot_skill_state(&target, &root);
            mount_skill_dir(&source_skill_dir, &target, &root)?;
            rollback.push(RollbackEntry::Skill { target, prior });
        }
        for target in cmd_mounts {
            let prior = snapshot_cmd_state(&target);
            mount_command_file(&source_cmd_file, &target, &root)?;
            rollback.push(RollbackEntry::Command { target, prior });
        }
        Ok(())
    })();

    if let Err(e) = apply_res {
        rollback_changes(rollback, &root);
        return Err(e);
    }

    config.skills.onboarded = true;
    config.skills.enabled = REGISTRY
        .iter()
        .filter(|s| requested.contains(s.id))
        .map(|s| s.id.to_string())
        .collect();
    save_config(home, config)?;

    Ok(scan_agents(home, config))
}

/// Remove all managed `sync-todo` skill symlinks/junctions/copies across all registered agents.
pub fn uninstall_all_skills(home: &Path, config: &mut AppConfig) -> Result<usize, String> {
    let root = app_root(home);
    let mut removed = 0usize;

    for spec in REGISTRY {
        for candidate in all_candidate_mount_paths(home, spec) {
            if unmount_skill_dir_if_managed(&candidate, &root)? {
                removed += 1;
            }
        }
        for cmd_rel in spec.command_mounts {
            if unmount_command_file_if_managed(&home.join(cmd_rel), &root)? {
                removed += 1;
            }
        }
    }

    for extra in &config.skills.extra_dirs {
        if extra.trim().is_empty() {
            continue;
        }
        let base = expand_home(extra, home);
        let target = if base.file_name().and_then(|n| n.to_str()) == Some("sync-todo") {
            base
        } else {
            base.join("sync-todo")
        };
        if unmount_skill_dir_if_managed(&target, &root)? {
            removed += 1;
        }
    }

    config.skills.enabled.clear();
    if root.join("config.json").exists() {
        save_config(home, config)?;
    }

    Ok(removed)
}
