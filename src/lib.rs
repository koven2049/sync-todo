pub mod agents;
pub mod board;
pub mod cli;
pub mod config;
#[cfg(feature = "gui")]
pub mod gui;

pub use agents::{apply_agents, scan_agents, uninstall_all_skills, AgentInfo};
pub use board::{
    Board, DeletePreview, Project, ProjectSummary, StageGroup, SyncPacket, Task,
};
pub use config::{
    app_root, ensure_initialized, expand_home, load_config, load_view_prefs, resolve_data_dir,
    save_config, save_view_prefs, user_home, AppConfig, SkillsConfig, SyncConfig, UiConfig,
    ViewPrefs,
};
