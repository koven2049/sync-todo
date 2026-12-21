use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{json, Value};
use tempfile::TempDir;

const TODO_BIN: &str = env!("CARGO_BIN_EXE_todo");

struct TestEnv {
    _tmp: TempDir,
    a: PathBuf,
    b: PathBuf,
}

impl TestEnv {
    fn new() -> Self {
        let tmp = TempDir::new().expect("create temp dir");
        let base = strip_windows_verbatim(fs::canonicalize(tmp.path()).expect("canonicalize temp dir"));
        let a = base.join("a");
        let b = base.join("b");
        for home in [&a, &b] {
            fs::create_dir_all(home.join(".agent-todos")).unwrap();
            fs::create_dir_all(home.join("project")).unwrap();
            fs::create_dir_all(home.join("other")).unwrap();
            fs::write(
                home.join(".agent-todos/board.json"),
                r#"{"updated_at":"","projects":[]}"#,
            )
            .unwrap();
        }
        Self { _tmp: tmp, a, b }
    }

    fn cli(&self, home: &Path, args: &[&str], data: Option<&Value>, fail: bool, cwd: &Path) -> String {
        let mut cmd = Command::new(TODO_BIN);
        cmd.args(args)
            .current_dir(cwd)
            .env_clear()
            .env("HOME", home)
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        if data.is_some() {
            cmd.stdin(Stdio::piped());
        } else {
            cmd.stdin(Stdio::null());
        }

        let mut child = cmd.spawn().expect("spawn todo");
        if let Some(val) = data {
            if let Some(mut stdin) = child.stdin.take() {
                let payload = serde_json::to_string(val).unwrap();
                stdin.write_all(payload.as_bytes()).unwrap();
            }
        }

        let out = child.wait_with_output().expect("wait todo");
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        let failed = !out.status.success();
        assert_eq!(
            failed, fail,
            "args={args:?} expected fail={fail}, got status={} stdout={stdout:?} stderr={stderr:?}",
            out.status
        );
        if fail {
            assert_eq!(stdout, "", "failing CLI must leave stdout empty; stderr={stderr:?}");
        }
        stdout
    }

    fn cli_default(&self, home: &Path, args: &[&str], data: Option<&Value>, fail: bool) -> String {
        let cwd = home.join("project");
        self.cli(home, args, data, fail, &cwd)
    }

    fn board_path(&self, home: &Path) -> PathBuf {
        let root = home.join(".agent-todos");
        if root.join("config.json").exists() || root.join("data/board.json").exists() {
            root.join("data/board.json")
        } else {
            root.join("board.json")
        }
    }

    fn board_md_path(&self, home: &Path) -> PathBuf {
        let root = home.join(".agent-todos");
        if root.join("config.json").exists() || root.join("data/board.json").exists() {
            root.join("data/board.md")
        } else {
            root.join("board.md")
        }
    }

    fn board(&self, home: &Path) -> Value {
        let raw = fs::read_to_string(self.board_path(home)).expect("read board.json");
        serde_json::from_str(&raw).expect("parse board.json")
    }

    fn send(&self, source: &Path, dest: &Path) {
        let packet = json!({
            "home": source.to_string_lossy(),
            "protocol": 1,
            "board": self.board(source),
        });
        self.cli_default(dest, &["receive"], Some(&packet), false);
    }

    fn add(&self, home: &Path, title: &str, cwd_rel: &str, fail: bool) -> String {
        let payload = json!({
            "tasks": [{"title": title, "direction": "测试"}]
        });
        let cwd = home.join(cwd_rel);
        self.cli(home, &["upsert", "--agent", "Kimi"], Some(&payload), fail, &cwd)
    }

    fn add_default(&self, home: &Path, title: &str) -> String {
        self.add(home, title, "project", false)
    }
}

fn strip_windows_verbatim(path: PathBuf) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        return PathBuf::from(rest);
    }
    path
}

fn path_to_file_uri(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let raw = raw.strip_prefix("//?/").unwrap_or(&raw);
    let mut encoded = String::from("file://");
    if !raw.starts_with('/') {
        encoded.push('/');
    }
    for byte in raw.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => {
                encoded.push(*byte as char);
            }
            _ => {
                encoded.push_str(&format!("%{:02X}", byte));
            }
        }
    }
    encoded
}

#[test]
fn remove_only_seed_projects() {
    let env = TestEnv::new();
    for home in [&env.a, &env.b] {
        fs::remove_file(home.join(".agent-todos/board.json")).unwrap();
        env.cli_default(home, &["init"], None, false);
        env.add_default(home, "真实任务");
    }

    let real = env.board(&env.a)["projects"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();

    env.cli_default(&env.a, &["remove-demos"], None, false);
    assert_eq!(env.board(&env.a)["projects"], json!([real]));

    env.send(&env.b, &env.a);
    env.send(&env.a, &env.b);

    let expected_key = real["key"].as_str().unwrap();
    for home in [&env.a, &env.b] {
        let board = env.board(home);
        let keys: Vec<&str> = board["projects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["key"].as_str().unwrap())
            .collect();
        assert_eq!(keys, vec![expected_key]);
        let listed: Value = serde_json::from_str(&env.cli_default(home, &["list"], None, false)).unwrap();
        assert_eq!(listed.as_array().unwrap().len(), 1);
        assert_eq!(listed[0]["key"], expected_key);
        let md = fs::read_to_string(env.board_md_path(home)).unwrap();
        assert!(!md.contains("示例"));
    }
}

#[test]
fn workspace_names() {
    let env = TestEnv::new();
    let base = env.a.join(".gemini/config/projects");
    fs::create_dir_all(&base).unwrap();
    let project = env.a.join("中文 文件").join("2026");
    fs::create_dir_all(&project).unwrap();
    let config = base.join("workspace.json");

    let configure = |label: &str, resources: Value| {
        let body = json!({
            "name": label,
            "projectResources": { "resources": resources }
        });
        fs::write(&config, serde_json::to_string(&body).unwrap()).unwrap();
    };

    let folder = json!({ "folderUri": path_to_file_uri(&project) });
    configure("公众号文章", json!([folder]));
    let shown: Value = serde_json::from_str(&env.cli(&env.a, &["show"], None, false, &project)).unwrap();
    assert_eq!(shown["name"], "公众号文章");

    env.cli(
        &env.a,
        &["upsert", "--agent", "Kimi"],
        Some(&json!({"tasks": [{"title": "待编辑", "direction": "测试"}]})),
        false,
        &project,
    );
    let original = env.board(&env.a)["projects"][0].clone();

    env.send(&env.a, &env.b);
    configure("专栏", json!([{"gitFolder": folder}]));
    env.send(&env.b, &env.a);

    let latest = env.board(&env.a)["projects"][0].clone();
    assert_eq!(latest["name"], "专栏");
    assert_eq!(latest["stages"], original["stages"]);
    assert_eq!(latest["key"], original["key"]);

    env.send(&env.a, &env.b);
    assert_eq!(env.board(&env.b)["projects"][0]["name"], "专栏");

    env.cli(
        &env.a,
        &["upsert", "--agent", "Codex"],
        Some(&json!({"name": "自定义"})),
        false,
        &project,
    );
    env.send(&env.b, &env.a);
    assert_eq!(env.board(&env.a)["projects"][0]["name"], "自定义");

    let other_folder = json!({ "folderUri": path_to_file_uri(&env.a.join("project")) });
    configure("多目录", json!([folder, other_folder]));
    let proj_shown: Value = serde_json::from_str(&env.cli_default(&env.a, &["show"], None, false)).unwrap();
    assert_eq!(proj_shown["name"], "project");

    fs::write(base.join("bad.json"), "{").unwrap();
    env.cli_default(
        &env.a,
        &["upsert", "--agent", "Codex"],
        Some(&json!({
            "workspace_name": "客户端名称",
            "tasks": [{"title": "任务", "direction": "产品"}]
        })),
        false,
    );
    let updated_shown: Value = serde_json::from_str(&env.cli_default(&env.a, &["show"], None, false)).unwrap();
    assert_eq!(updated_shown["name"], "客户端名称");
}

#[test]
fn concurrent() {
    let env = TestEnv::new();
    std::thread::scope(|s| {
        let mut handles = Vec::new();
        for i in 0..24usize {
            let env_ref = &env;
            handles.push(s.spawn(move || {
                let title = (i % 12).to_string();
                env_ref.add_default(&env_ref.a, &title);
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
    });

    env.add(&env.a, "0", "other", false);
    let board = env.board(&env.a);
    let counts: Vec<usize> = board["projects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["stages"]["一阶段"]["tasks"].as_array().unwrap().len())
        .collect();
    assert_eq!(counts, vec![12, 1]);

    let md = fs::read_to_string(env.board_md_path(&env.a)).unwrap();
    assert_eq!(md.matches("- [ ]").count(), 13);
}

#[test]
fn field_merge() {
    let env = TestEnv::new();
    env.add_default(&env.a, "初稿");
    env.send(&env.a, &env.b);

    let p: Value = serde_json::from_str(&env.cli_default(&env.b, &["show"], None, false)).unwrap();
    assert_eq!(p["path"], env.b.join("project").to_string_lossy().as_ref());
    let tid = p["stages"]["一阶段"]["tasks"][0]["id"].as_str().unwrap().to_string();

    env.cli_default(&env.b, &["toggle", &tid], None, false);
    env.cli_default(
        &env.a,
        &["upsert", "--agent", "Codex"],
        Some(&json!({"tasks": [{"id": tid, "title": "定稿", "stage": "二阶段"}]})),
        false,
    );
    env.add_default(&env.a, "调研");
    env.add_default(&env.b, "验收");
    env.send(&env.a, &env.b);
    env.send(&env.b, &env.a);

    for home in [&env.a, &env.b] {
        let proj: Value = serde_json::from_str(&env.cli_default(home, &["show"], None, false)).unwrap();
        let t = &proj["stages"]["二阶段"]["tasks"][0];
        assert_eq!(t["title"], "定稿");
        assert_eq!(t["done"], true);

        let stage1_titles: BTreeSet<&str> = proj["stages"]["一阶段"]["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["title"].as_str().unwrap())
            .collect();
        let expected: BTreeSet<&str> = ["调研", "验收"].into_iter().collect();
        assert_eq!(stage1_titles, expected);
    }
}

#[test]
fn archive() {
    let env = TestEnv::new();
    env.add_default(&env.a, "保留");
    env.add(&env.a, "完成", "other", false);

    let p = env.board(&env.a)["projects"][1].clone();
    let tid = p["stages"]["一阶段"]["tasks"][0]["id"].as_str().unwrap();
    let pkey = p["key"].as_str().unwrap();

    env.cli_default(&env.a, &["toggle", tid], None, false);
    env.send(&env.a, &env.b);
    env.cli_default(&env.a, &["archive-completed"], None, false);
    env.send(&env.a, &env.b);

    let archived_flags: Vec<bool> = env.board(&env.b)["projects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.get("archived").and_then(Value::as_bool).unwrap_or(false))
        .collect();
    assert_eq!(archived_flags, vec![false, true]);

    env.cli_default(&env.b, &["restore", pkey], None, false);
    env.send(&env.b, &env.a);
    assert_eq!(
        env.board(&env.a)["projects"][1]
            .get("archived")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        false
    );
}

#[test]
fn set_done_can_repeat_and_reopen() {
    let env = TestEnv::new();
    env.add_default(&env.a, "校对");
    env.add_default(&env.a, "发布");

    let tasks = env.board(&env.a)["projects"][0]["stages"]["一阶段"]["tasks"]
        .as_array()
        .unwrap()
        .clone();
    let tid = tasks[0]["id"].as_str().unwrap().to_string();
    let other = tasks[1].clone();

    let done: Value = serde_json::from_str(&env.cli_default(
        &env.a,
        &["set-done", "--", &tid, "1"],
        None,
        false,
    ))
    .unwrap();
    assert_eq!(done["projects"][0]["stages"]["一阶段"]["tasks"][0]["done"], true);

    let repeat_done: Value = serde_json::from_str(&env.cli_default(
        &env.a,
        &["set-done", "--", &tid, "1"],
        None,
        false,
    ))
    .unwrap();
    assert_eq!(repeat_done, done);

    env.send(&env.a, &env.b);
    let reopened: Value = serde_json::from_str(&env.cli_default(
        &env.b,
        &["set-done", "--", &tid, "0"],
        None,
        false,
    ))
    .unwrap();
    let repeat_reopened: Value = serde_json::from_str(&env.cli_default(
        &env.b,
        &["set-done", "--", &tid, "0"],
        None,
        false,
    ))
    .unwrap();
    assert_eq!(repeat_reopened, reopened);

    env.send(&env.b, &env.a);
    let restored = env.board(&env.a)["projects"][0]["stages"]["一阶段"]["tasks"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(restored[0]["done"], false);
    assert_eq!(restored[1], other);

    env.cli_default(&env.a, &["set-done", "--", "missing", "1"], None, true);
    env.cli_default(&env.a, &["set-done", "--", "-id", "1"], None, true);
    env.cli_default(&env.a, &["set-done", "--", &tid, "true"], None, true);
}

#[test]
fn delete_requires_current_snapshot_and_keeps_files() {
    let env = TestEnv::new();
    let actual_file = env.a.join("project/original.txt");
    fs::write(&actual_file, "preserve").unwrap();

    env.add_default(&env.a, "已完成任务");
    env.add_default(&env.a, "待处理任务");
    env.add(&env.a, "其他项目", "other", false);

    let projects = env.board(&env.a)["projects"].as_array().unwrap().clone();
    let project = &projects[0];
    let other = &projects[1];
    let key = project["key"].as_str().unwrap().to_string();
    let other_key = other["key"].as_str().unwrap().to_string();
    let tid = project["stages"]["一阶段"]["tasks"][0]["id"].as_str().unwrap().to_string();

    env.cli_default(&env.a, &["set-done", "--", &tid, "1"], None, false);

    let root = env.a.join(".agent-todos");
    let markdown = root.join("board.md");
    fs::remove_file(&markdown).unwrap();
    let before = fs::read(root.join("board.json")).unwrap();

    let preview: Value = serde_json::from_str(&env.cli_default(
        &env.a,
        &["preview-delete", "--", &key],
        None,
        false,
    ))
    .unwrap();
    let preview_keys: BTreeSet<&str> = preview.as_object().unwrap().keys().map(String::as_str).collect();
    let expected_keys: BTreeSet<&str> = ["key", "name", "total", "remaining", "token"].into_iter().collect();
    assert_eq!(preview_keys, expected_keys);
    assert_eq!(preview["key"], key);
    assert_eq!(preview["name"], "project");
    assert_eq!(preview["total"], 2);
    assert_eq!(preview["remaining"], 1);

    let token = preview["token"].as_str().unwrap().to_string();
    assert!((16..=64).contains(&token.len()));
    assert!(token.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')));

    assert_eq!(fs::read(root.join("board.json")).unwrap(), before);
    assert!(!markdown.exists());

    env.cli_default(&env.a, &["delete-project", "--", &key], None, true);
    env.cli_default(
        &env.a,
        &["delete-project", "--confirm", &token, "--", &other_key],
        None,
        true,
    );

    env.cli_default(&env.a, &["set-done", "--", &tid, "0"], None, false);
    let updated = env.board(&env.a);
    env.cli_default(
        &env.a,
        &["delete-project", "--confirm", &token, "--", &key],
        None,
        true,
    );
    assert_eq!(env.board(&env.a), updated);

    let fresh: Value = serde_json::from_str(&env.cli_default(
        &env.a,
        &["preview-delete", "--", &key],
        None,
        false,
    ))
    .unwrap();
    let fresh_token = fresh["token"].as_str().unwrap().to_string();
    assert_ne!(fresh_token, token);

    env.add(&env.a, "另一组的新任务", "other", false);
    let other_latest = env.board(&env.a)["projects"][1].clone();
    let deleted: Value = serde_json::from_str(&env.cli_default(
        &env.a,
        &["delete-project", "--confirm", &fresh_token, "--", &key],
        None,
        false,
    ))
    .unwrap();
    assert_eq!(env.board(&env.a), deleted);
    assert_eq!(deleted["projects"], json!([other_latest]));

    let md_text = fs::read_to_string(&markdown).unwrap();
    assert!(!md_text.contains("待处理任务"));
    assert!(md_text.contains("其他项目"));
    assert_eq!(fs::read_to_string(&actual_file).unwrap(), "preserve");

    env.cli_default(&env.a, &["preview-delete", "--", "-key"], None, true);
    env.cli_default(
        &env.a,
        &["delete-project", "--confirm", &fresh_token, "--", "-key"],
        None,
        true,
    );
    env.cli_default(
        &env.a,
        &["delete-project", "--confirm", &fresh_token, "--", &key],
        None,
        true,
    );
    env.cli_default(&env.a, &["restore", &key], None, true);
}

#[test]
fn sync_delete_dominates_queued_edits_but_allows_new_generation() {
    let env = TestEnv::new();
    env.add_default(&env.a, "同名");
    env.add(&env.a, "独立项目", "other", false);
    env.send(&env.a, &env.b);

    let project = env.board(&env.a)["projects"][0].clone();
    let key = project["key"].as_str().unwrap().to_string();
    let old_tid = project["stages"]["一阶段"]["tasks"][0]["id"].as_str().unwrap().to_string();

    let delete = |home: &Path| {
        let preview: Value = serde_json::from_str(&env.cli_default(
            home,
            &["preview-delete", "--", &key],
            None,
            false,
        ))
        .unwrap();
        let tok = preview["token"].as_str().unwrap();
        env.cli_default(home, &["delete-project", "--confirm", tok, "--", &key], None, false);
    };

    let packet = |home: &Path| -> Value {
        json!({
            "home": home.to_string_lossy(),
            "protocol": 1,
            "board": env.board(home),
        })
    };

    let original = packet(&env.b);
    delete(&env.a);
    env.add_default(&env.b, "离线新增");
    env.cli_default(&env.b, &["set-done", "--", &old_tid, "1"], None, false);
    env.cli_default(&env.b, &["set-done", "--", &old_tid, "0"], None, false);
    let queued = packet(&env.b);

    env.send(&env.b, &env.a);
    env.send(&env.a, &env.b);
    for home in [&env.a, &env.b] {
        env.cli_default(home, &["receive"], Some(&original), false);
        let board = env.board(home);
        let names: Vec<&str> = board["projects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, vec!["other"]);
        let md = fs::read_to_string(env.board_md_path(home)).unwrap();
        assert!(!md.contains("离线新增"));
    }

    env.add_default(&env.a, "同名");
    env.add_default(&env.b, "删除后新增");
    env.cli_default(&env.a, &["receive"], Some(&queued), false);
    env.send(&env.a, &env.b);
    env.send(&env.b, &env.a);

    for home in [&env.a, &env.b] {
        let shown: Value = serde_json::from_str(&env.cli_default(home, &["show"], None, false)).unwrap();
        let tasks = shown["stages"]["一阶段"]["tasks"].as_array().unwrap();
        let titles: BTreeSet<&str> = tasks.iter().map(|t| t["title"].as_str().unwrap()).collect();
        let ids: BTreeSet<&str> = tasks.iter().map(|t| t["id"].as_str().unwrap()).collect();
        let expected_titles: BTreeSet<&str> = ["同名", "删除后新增"].into_iter().collect();
        assert_eq!(titles, expected_titles);
        assert!(!ids.contains(old_tid.as_str()));
    }

    let first_generation = packet(&env.a);
    delete(&env.b);
    env.send(&env.b, &env.a);
    env.cli_default(&env.a, &["receive"], Some(&first_generation), false);

    let board_a = env.board(&env.a);
    let final_names: Vec<&str> = board_a["projects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(final_names, vec!["other"]);
}

#[test]
fn invalid_update() {
    let env = TestEnv::new();
    env.add_default(&env.a, "原有");
    let old = env.board(&env.a);

    env.cli_default(
        &env.a,
        &["upsert", "--agent", "Codex"],
        Some(&json!({
            "tasks": [
                {"title": "回滚", "direction": "前端"},
                {"title": "错", "direction": "测试", "done": "false"}
            ]
        })),
        true,
    );
    assert_eq!(env.board(&env.a), old);

    let path = env.a.join(".agent-todos/board.json");
    fs::write(&path, "{").unwrap();
    env.add(&env.a, "不应覆盖", "project", true);
    assert_eq!(fs::read_to_string(&path).unwrap(), "{");
}

#[test]
fn v2_custom_data_dir_obsidian_vault() {
    let env = TestEnv::new();
    fs::remove_file(env.a.join(".agent-todos/board.json")).unwrap();

    let vault = env.a.join("Documents").join("Obsidian").join("Todos");
    let cfg = json!({
        "data_dir": "~/Documents/Obsidian/Todos"
    });
    fs::write(
        env.a.join(".agent-todos/config.json"),
        serde_json::to_string_pretty(&cfg).unwrap(),
    )
    .unwrap();

    env.cli_default(&env.a, &["init"], None, false);
    env.add_default(&env.a, "Vault 任务");

    assert!(vault.join("board.json").is_file());
    assert!(vault.join("board.md").is_file());
    assert!(!env.a.join(".agent-todos/data/board.json").exists());

    let md = fs::read_to_string(vault.join("board.md")).unwrap();
    assert!(md.contains("Vault 任务"));

    let exported = env.cli_default(&env.a, &["export"], None, false);
    assert_eq!(exported.trim(), vault.join("board.md").to_string_lossy());

    let cfg_path = env.cli_default(&env.a, &["config", "--path"], None, false);
    assert_eq!(
        cfg_path.trim(),
        env.a.join(".agent-todos").join("config.json").to_string_lossy()
    );
    let cfg_json: Value =
        serde_json::from_str(&env.cli_default(&env.a, &["config"], None, false)).unwrap();
    assert_eq!(cfg_json["data_dir"], vault.to_string_lossy().as_ref());
}

#[test]
fn v2_legacy_migration_on_init() {
    let env = TestEnv::new();
    env.add_default(&env.a, "遗留任务");

    let root = env.a.join(".agent-todos");
    fs::write(
        root.join("view.json"),
        r#"{"theme":2,"folded":true,"selected":"project"}"#,
    )
    .unwrap();
    fs::write(
        root.join("sync.json"),
        r#"{"peer":"alice@mac-mini.local"}"#,
    )
    .unwrap();

    env.cli_default(&env.a, &["init"], None, false);

    assert!(!root.join("board.json").exists());
    assert!(!root.join("view.json").exists());
    assert!(root.join("data/board.json").is_file());
    assert!(root.join("data/board.md").is_file());
    assert!(root.join("state/view.json").is_file());
    assert!(root.join("config.json").is_file());

    let migrated_board: Value =
        serde_json::from_str(&fs::read_to_string(root.join("data/board.json")).unwrap()).unwrap();
    assert_eq!(
        migrated_board["projects"][0]["stages"]["一阶段"]["tasks"][0]["title"],
        "遗留任务"
    );

    let migrated_view: Value =
        serde_json::from_str(&fs::read_to_string(root.join("state/view.json")).unwrap()).unwrap();
    assert_eq!(migrated_view["theme"], 2);
    assert_eq!(migrated_view["folded"], true);

    let pair_out = env.cli_default(&env.a, &["pair"], None, false);
    assert!(pair_out.contains("alice@mac-mini.local"));

    env.cli_default(&env.a, &["pair", "invalid-peer"], None, true);
    env.cli_default(&env.a, &["pair", "bob@host", "--interval", "5"], None, true);
    env.cli_default(&env.a, &["pair", "bob@host", "--interval", "15"], None, false);
    let pair_updated = env.cli_default(&env.a, &["pair"], None, false);
    assert!(pair_updated.contains("bob@host"));
    assert!(pair_updated.contains("15s"));
    env.cli_default(&env.a, &["pair", "--clear"], None, false);
    assert!(env.cli_default(&env.a, &["pair"], None, false).contains("(not configured)"));
}

#[test]
fn v2_agents_scan_partial_enable_protection_and_uninstall() {
    let env = TestEnv::new();
    fs::remove_file(env.a.join(".agent-todos/board.json")).unwrap();

    fs::create_dir_all(env.a.join(".claude")).unwrap();
    fs::create_dir_all(env.a.join(".codex")).unwrap();

    // User-owned skill directory that must NEVER be overwritten or deleted.
    let user_cursor_skill = env.a.join(".cursor/skills/sync-todo");
    fs::create_dir_all(&user_cursor_skill).unwrap();
    fs::write(user_cursor_skill.join("custom.txt"), "keep me").unwrap();

    env.cli_default(&env.a, &["init", "--no-agents"], None, false);

    let scanned: Value =
        serde_json::from_str(&env.cli_default(&env.a, &["agents", "--json"], None, false)).unwrap();
    let arr = scanned.as_array().unwrap();
    let claude = arr.iter().find(|x| x["id"] == "claude-code").unwrap();
    let codex = arr.iter().find(|x| x["id"] == "codex").unwrap();
    assert_eq!(claude["detected"], true);
    assert_eq!(claude["enabled"], false);
    assert_eq!(codex["detected"], true);
    assert_eq!(codex["enabled"], false);

    let enabled: Value = serde_json::from_str(&env.cli_default(
        &env.a,
        &["agents", "--enable", "claude-code", "--json"],
        None,
        false,
    ))
    .unwrap();
    let e_arr = enabled.as_array().unwrap();
    assert_eq!(e_arr.iter().find(|x| x["id"] == "claude-code").unwrap()["enabled"], true);
    assert_eq!(e_arr.iter().find(|x| x["id"] == "codex").unwrap()["enabled"], false);

    let claude_link = env.a.join(".claude/skills/sync-todo");
    let codex_link = env.a.join(".codex/skills/sync-todo");
    assert!(claude_link.join("SKILL.md").is_file());
    assert!(!codex_link.exists() && fs::symlink_metadata(&codex_link).is_err());

    #[cfg(unix)]
    {
        let meta = fs::symlink_metadata(&claude_link).unwrap();
        assert!(meta.file_type().is_symlink());
        let target = fs::read_link(&claude_link).unwrap();
        assert_eq!(target, env.a.join(".agent-todos/skill/sync-todo"));
    }

    // Refuses to overwrite user-owned directory
    env.cli_default(&env.a, &["agents", "--enable", "cursor"], None, true);
    assert_eq!(
        fs::read_to_string(user_cursor_skill.join("custom.txt")).unwrap(),
        "keep me"
    );

    // Uninstall removes managed symlink but keeps user-owned dir and data
    env.cli_default(&env.a, &["uninstall"], None, false);
    assert!(fs::symlink_metadata(&claude_link).is_err());
    assert!(env.a.join(".agent-todos/data/board.json").is_file());
    assert_eq!(
        fs::read_to_string(user_cursor_skill.join("custom.txt")).unwrap(),
        "keep me"
    );

    // Re-enable claude-code and codex, then uninstall --purge-data removes ~/.agent-todos too
    env.cli_default(&env.a, &["agents", "--enable", "claude-code,codex"], None, false);
    assert!(claude_link.join("SKILL.md").is_file());
    assert!(codex_link.join("SKILL.md").is_file());

    env.cli_default(&env.a, &["uninstall", "--purge-data", "--yes"], None, false);
    assert!(fs::symlink_metadata(&claude_link).is_err());
    assert!(fs::symlink_metadata(&codex_link).is_err());
    assert!(!env.a.join(".agent-todos").exists());
    assert_eq!(
        fs::read_to_string(user_cursor_skill.join("custom.txt")).unwrap(),
        "keep me"
    );

    // Also verify `init --all-agents` and `agents --none` on env.b
    fs::remove_file(env.b.join(".agent-todos/board.json")).unwrap();
    fs::create_dir_all(env.b.join(".claude")).unwrap();
    fs::create_dir_all(env.b.join(".codex")).unwrap();
    env.cli_default(&env.b, &["init", "--all-agents"], None, false);
    assert!(env.b.join(".claude/skills/sync-todo/SKILL.md").is_file());
    assert!(env.b.join(".codex/skills/sync-todo/SKILL.md").is_file());

    let none_out: Value = serde_json::from_str(&env.cli_default(
        &env.b,
        &["agents", "--none", "--json"],
        None,
        false,
    ))
    .unwrap();
    assert!(none_out
        .as_array()
        .unwrap()
        .iter()
        .all(|a| a["enabled"] == false));
    assert!(fs::symlink_metadata(env.b.join(".claude/skills/sync-todo")).is_err());
    assert!(fs::symlink_metadata(env.b.join(".codex/skills/sync-todo")).is_err());
}

#[test]
fn p0_never_deletes_user_owned_skill_with_sync_helper_and_notes() {
    let env = TestEnv::new();
    fs::remove_file(env.a.join(".agent-todos/board.json")).unwrap();
    fs::create_dir_all(env.a.join(".claude/skills/sync-todo")).unwrap();
    fs::write(env.a.join(".claude/skills/sync-todo/SKILL.md"), "user skill").unwrap();
    fs::write(
        env.a.join(".claude/skills/sync-todo/sync_helper.py"),
        "print('user script')",
    )
    .unwrap();
    fs::write(
        env.a.join(".claude/skills/sync-todo/my-notes.md"),
        "keep my notes",
    )
    .unwrap();

    #[cfg(unix)]
    {
        let external_dir = env.a.join(".agents/skills/sync-todo");
        fs::create_dir_all(&external_dir).unwrap();
        fs::write(external_dir.join("SKILL.md"), "external user skill").unwrap();
        fs::create_dir_all(env.a.join(".codex/skills")).unwrap();
        std::os::unix::fs::symlink(&external_dir, env.a.join(".codex/skills/sync-todo")).unwrap();
    }

    env.cli_default(&env.a, &["init", "--no-agents"], None, false);

    // Enabling claude-code must refuse to overwrite user directory with sync_helper.py
    env.cli_default(&env.a, &["agents", "--enable", "claude-code"], None, true);

    #[cfg(unix)]
    {
        // Enabling codex must refuse to overwrite external symlink outside app root
        env.cli_default(&env.a, &["agents", "--enable", "codex"], None, true);
    }

    // Disabling all / uninstalling must NEVER touch user-owned skill or external symlink
    env.cli_default(&env.a, &["agents", "--none"], None, false);
    env.cli_default(&env.a, &["uninstall"], None, false);

    assert_eq!(
        fs::read_to_string(env.a.join(".claude/skills/sync-todo/SKILL.md")).unwrap(),
        "user skill"
    );
    assert_eq!(
        fs::read_to_string(env.a.join(".claude/skills/sync-todo/sync_helper.py")).unwrap(),
        "print('user script')"
    );
    assert_eq!(
        fs::read_to_string(env.a.join(".claude/skills/sync-todo/my-notes.md")).unwrap(),
        "keep my notes"
    );

    #[cfg(unix)]
    {
        assert!(fs::symlink_metadata(env.a.join(".codex/skills/sync-todo")).is_ok());
        assert_eq!(
            fs::read_to_string(env.a.join(".agents/skills/sync-todo/SKILL.md")).unwrap(),
            "external user skill"
        );
    }
}

#[test]
fn p0_managed_copy_dir_preserves_extra_user_file() {
    let env = TestEnv::new();
    fs::remove_file(env.a.join(".agent-todos/board.json")).unwrap();
    env.cli_default(&env.a, &["init", "--no-agents"], None, false);

    // Managed fallback dir WITH an extra user file `my-notes.md`
    let claude_skill = env.a.join(".claude/skills/sync-todo");
    fs::create_dir_all(&claude_skill).unwrap();
    fs::write(claude_skill.join("SKILL.md"), "managed copy").unwrap();
    fs::write(claude_skill.join(".managed-by-agent-todo"), "agent-todo\n").unwrap();
    fs::write(claude_skill.join("my-notes.md"), "important user note").unwrap();

    // Clean managed fallback dir WITHOUT extra files
    let codex_skill = env.a.join(".codex/skills/sync-todo");
    fs::create_dir_all(&codex_skill).unwrap();
    fs::write(codex_skill.join("SKILL.md"), "managed copy").unwrap();
    fs::write(codex_skill.join(".managed-by-agent-todo"), "agent-todo\n").unwrap();

    // Re-mounting over claude_skill with my-notes.md must be refused
    env.cli_default(&env.a, &["agents", "--enable", "claude-code"], None, true);

    // Uninstall must remove clean managed copy dir, but preserve claude_skill with my-notes.md
    env.cli_default(&env.a, &["uninstall"], None, false);

    assert!(!codex_skill.exists());
    assert!(claude_skill.is_dir());
    assert_eq!(
        fs::read_to_string(claude_skill.join("my-notes.md")).unwrap(),
        "important user note"
    );
}

#[test]
fn p0_offline_dual_delete_and_recreate_keeps_new_task() {
    let env = TestEnv::new();
    env.add_default(&env.a, "旧任务");
    env.send(&env.a, &env.b);

    let key = env.board(&env.a)["projects"][0]["key"]
        .as_str()
        .unwrap()
        .to_string();

    let delete_proj = |home: &Path| {
        let preview: Value = serde_json::from_str(&env.cli_default(
            home,
            &["preview-delete", "--", &key],
            None,
            false,
        ))
        .unwrap();
        let tok = preview["token"].as_str().unwrap();
        env.cli_default(
            home,
            &["delete-project", "--confirm", tok, "--", &key],
            None,
            false,
        );
    };

    // Offline on A: delete P1, then recreate P2 with a brand-new task
    delete_proj(&env.a);
    env.add_default(&env.a, "新任务");

    // Offline on B (happens AFTER A's recreate, so B's deletion marker is newer): delete old P1
    std::thread::sleep(std::time::Duration::from_millis(2));
    delete_proj(&env.b);

    // Sync both ways
    env.send(&env.a, &env.b);
    env.send(&env.b, &env.a);

    for home in [&env.a, &env.b] {
        let board = env.board(home);
        let projects = board["projects"].as_array().unwrap();
        assert_eq!(projects.len(), 1, "expected surviving recreated project on {home:?}");
        let tasks = projects[0]["stages"]["一阶段"]["tasks"].as_array().unwrap();
        let titles: Vec<&str> = tasks.iter().map(|t| t["title"].as_str().unwrap()).collect();
        assert_eq!(titles, vec!["新任务"]);
    }
}

#[test]
fn p0_uninstall_purge_data_refuses_uninitialized_and_preserves_unrelated_files() {
    let env = TestEnv::new();

    // Case 1: uninitialized custom root containing user data -> MUST refuse and preserve files
    let uninit_root = env.a.join("uninit-root");
    fs::create_dir_all(&uninit_root).unwrap();
    fs::write(uninit_root.join("user-important.txt"), "do not delete").unwrap();

    let out = Command::new(TODO_BIN)
        .args(["uninstall", "--purge-data", "--yes"])
        .env_clear()
        .env("HOME", &env.a)
        .env("AGENT_TODOS_HOME", &uninit_root)
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert_eq!(
        fs::read_to_string(uninit_root.join("user-important.txt")).unwrap(),
        "do not delete"
    );

    // Case 2: initialized root with unrelated user files inside root and data_dir
    fs::remove_file(env.a.join(".agent-todos/board.json")).unwrap();
    env.cli_default(&env.a, &["init", "--no-agents"], None, false);
    env.add_default(&env.a, "待清理任务");
    let root = env.a.join(".agent-todos");
    fs::write(root.join("notes.md"), "my personal notes").unwrap();
    fs::write(root.join("data/extra-note.md"), "keep data note").unwrap();

    // Without --yes in non-TTY, must fail and keep everything
    env.cli_default(&env.a, &["uninstall", "--purge-data"], None, true);
    assert!(root.join("config.json").is_file());
    assert!(root.join("data/board.json").is_file());

    // With --yes, removes managed files/data while preserving unrelated user files
    env.cli_default(&env.a, &["uninstall", "--purge-data", "--yes"], None, false);
    assert!(!root.join("config.json").exists());
    assert!(!root.join("data/board.json").exists());
    assert!(!root.join("skill/sync-todo/SKILL.md").exists());
    assert_eq!(
        fs::read_to_string(root.join("notes.md")).unwrap(),
        "my personal notes"
    );
    assert_eq!(
        fs::read_to_string(root.join("data/extra-note.md")).unwrap(),
        "keep data note"
    );
}

#[test]
fn antigravity_config_dir_detection_and_mount() {
    let env = TestEnv::new();
    fs::remove_file(env.a.join(".agent-todos/board.json")).unwrap();
    fs::create_dir_all(env.a.join(".gemini/config/projects")).unwrap();

    env.cli_default(&env.a, &["init", "--no-agents"], None, false);
    let scanned: Value =
        serde_json::from_str(&env.cli_default(&env.a, &["agents", "--json"], None, false)).unwrap();
    let arr = scanned.as_array().unwrap();
    let ag = arr.iter().find(|x| x["id"] == "antigravity").unwrap();
    let gc = arr.iter().find(|x| x["id"] == "gemini-cli").unwrap();
    assert_eq!(ag["detected"], true);
    assert_eq!(gc["detected"], false);

    let applied: Value = serde_json::from_str(&env.cli_default(
        &env.a,
        &["agents", "--enable", "antigravity", "--json"],
        None,
        false,
    ))
    .unwrap();
    let ag_after = applied
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == "antigravity")
        .unwrap();
    assert_eq!(ag_after["enabled"], true);
    assert!(env.a.join(".gemini/config/skills/sync-todo/SKILL.md").is_file());
    assert!(!env.a.join(".gemini/skills/sync-todo").exists());

    env.cli_default(&env.a, &["uninstall"], None, false);
    assert!(fs::symlink_metadata(env.a.join(".gemini/config/skills/sync-todo")).is_err());
}

#[test]
fn apply_agents_rollback_on_conflict() {
    let env = TestEnv::new();
    fs::remove_file(env.a.join(".agent-todos/board.json")).unwrap();
    fs::create_dir_all(env.a.join(".claude")).unwrap();
    fs::create_dir_all(env.a.join(".codex")).unwrap();

    let user_cursor = env.a.join(".cursor/skills/sync-todo");
    fs::create_dir_all(&user_cursor).unwrap();
    fs::write(user_cursor.join("custom.txt"), "user cursor skill").unwrap();

    env.cli_default(&env.a, &["init", "--no-agents"], None, false);
    env.cli_default(&env.a, &["agents", "--enable", "claude-code"], None, false);

    let claude_link = env.a.join(".claude/skills/sync-todo");
    assert!(claude_link.join("SKILL.md").is_file());

    // Attempting to apply codex + cursor (with user conflict) must fail atomically:
    // claude-code remains intact, codex is NOT mounted, cursor is untouched.
    env.cli_default(
        &env.a,
        &["agents", "--enable", "codex,cursor"],
        None,
        true,
    );

    assert!(claude_link.join("SKILL.md").is_file());
    assert!(fs::symlink_metadata(env.a.join(".codex/skills/sync-todo")).is_err());
    assert_eq!(
        fs::read_to_string(user_cursor.join("custom.txt")).unwrap(),
        "user cursor skill"
    );
}

#[test]
fn config_data_dir_change_migrates_existing_board() {
    let env = TestEnv::new();
    fs::remove_file(env.a.join(".agent-todos/board.json")).unwrap();
    env.cli_default(&env.a, &["init", "--no-agents"], None, false);
    env.add_default(&env.a, "重要项目任务");

    // Change data_dir to Obsidian vault
    let vault1 = env.a.join("Documents").join("Obsidian").join("Todos");
    let cfg_path = env.a.join(".agent-todos/config.json");
    let mut cfg: Value = serde_json::from_str(&fs::read_to_string(&cfg_path).unwrap()).unwrap();
    cfg["data_dir"] = json!("~/Documents/Obsidian/Todos");
    fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();

    env.cli_default(&env.a, &["init"], None, false);
    assert!(vault1.join("board.json").is_file());
    let md1 = fs::read_to_string(vault1.join("board.md")).unwrap();
    assert!(md1.contains("重要项目任务"));
    assert_eq!(
        fs::read_to_string(env.a.join(".agent-todos/state/last_data_dir.txt"))
            .unwrap()
            .trim(),
        vault1.to_string_lossy().as_ref()
    );

    // Change data_dir a second time to OneDrive
    let vault2 = env.a.join("OneDrive").join("Todos");
    cfg["data_dir"] = json!("~/OneDrive/Todos");
    fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();

    env.cli_default(&env.a, &["init"], None, false);
    assert!(vault2.join("board.json").is_file());
    let md2 = fs::read_to_string(vault2.join("board.md")).unwrap();
    assert!(md2.contains("重要项目任务"));
}

#[test]
fn custom_root_skill_bundle_and_md_failure_tolerance_and_sync_daemon() {
    let env = TestEnv::new();
    let custom_root = env.a.join("custom-root");
    let cwd = env.a.join("project");

    // 1. Custom AGENT_TODOS_HOME rewrites SKILL.md CLI path
    let out = Command::new(TODO_BIN)
        .args(["init", "--no-agents"])
        .current_dir(&cwd)
        .env_clear()
        .env("HOME", &env.a)
        .env("AGENT_TODOS_HOME", &custom_root)
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .output()
        .unwrap();
    assert!(out.status.success());
    let skill_text = fs::read_to_string(custom_root.join("skill").join("sync-todo").join("SKILL.md")).unwrap();
    assert!(skill_text.contains(&custom_root.join("bin").join("todo").to_string_lossy().into_owned()));

    // 2. board.md write failure does not fail upsert/delete, while export does propagate
    fs::remove_file(custom_root.join("data/board.md")).unwrap();
    fs::create_dir_all(custom_root.join("data/board.md")).unwrap();
    let mut upsert_cmd = Command::new(TODO_BIN)
        .args(["upsert", "--agent", "Codex"])
        .current_dir(&cwd)
        .env_clear()
        .env("HOME", &env.a)
        .env("AGENT_TODOS_HOME", &custom_root)
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    upsert_cmd
        .stdin
        .take()
        .unwrap()
        .write_all(r#"{"tasks":[{"title":"抗失败任务","direction":"测试"}]}"#.as_bytes())
        .unwrap();
    let upsert_out = upsert_cmd.wait_with_output().unwrap();
    assert!(upsert_out.status.success());

    let export_out = Command::new(TODO_BIN)
        .args(["export"])
        .current_dir(&cwd)
        .env_clear()
        .env("HOME", &env.a)
        .env("AGENT_TODOS_HOME", &custom_root)
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .output()
        .unwrap();
    assert!(!export_out.status.success());

    // 3. sync-daemon --once skips when state/app.lock is held by GUI
    fs::remove_dir(custom_root.join("data/board.md")).unwrap();
    {
        use fs2::FileExt;
        let lock_file = fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(custom_root.join("state/app.lock"))
            .unwrap();
        lock_file.lock_exclusive().unwrap();
        let daemon_out = Command::new(TODO_BIN)
            .args(["sync-daemon", "--once"])
            .current_dir(&cwd)
            .env_clear()
            .env("HOME", &env.a)
            .env("AGENT_TODOS_HOME", &custom_root)
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .output()
            .unwrap();
        assert!(daemon_out.status.success());
        let stdout = String::from_utf8_lossy(&daemon_out.stdout);
        assert!(stdout.contains("GUI is running"));
        let _ = lock_file.unlock();
    }
}
