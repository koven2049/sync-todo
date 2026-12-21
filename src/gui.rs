use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use fs2::FileExt;
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde_json::Value;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, Monitor, PhysicalPosition, State, WebviewWindow,
    WindowEvent,
};

use crate::agents::{self, AgentInfo};
use crate::board::{self, Board, DeletePreview};
use crate::config::{self, ViewPrefs};

const WINDOW_WIDTH: i32 = 340;
const MIN_WINDOW_HEIGHT: u32 = 52;
const MAX_WINDOW_HEIGHT: u32 = 1400;
const DEFAULT_TOP_MARGIN: i32 = 48;
const DEFAULT_RIGHT_OFFSET: i32 = 364;

const TRAY_ICON_BYTES: &[u8] = include_bytes!("../icons/tray.png");

const MENU_TOGGLE_PIN: &str = "toggle_pin";
const MENU_RESET_POS: &str = "reset_pos";
const MENU_MANAGE_AGENTS: &str = "manage_agents";
const MENU_SYNC_NOW: &str = "sync_now";
const MENU_OPEN_CONFIG: &str = "open_config";
const MENU_OPEN_DATA: &str = "open_data";
const MENU_QUIT: &str = "quit";

struct AppState {
    home: PathBuf,
    last_pos: Mutex<Option<(i32, i32)>>,
    last_height: Mutex<Option<u32>>,
    resizing: AtomicBool,
    pos_tx: Mutex<Option<mpsc::Sender<(i32, i32)>>>,
    cached_agents: Mutex<Option<Vec<AgentInfo>>>,
    suppress_watcher_until: Mutex<Option<Instant>>,
    _instance_lock: Option<fs::File>,
}

#[cfg(target_os = "macos")]
#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGWindowLevelForKey(key: i32) -> i32;
}

fn same_file_metadata(src: &Path, dst: &Path) -> bool {
    let Ok(dst_meta) = fs::symlink_metadata(dst) else {
        return false;
    };
    if dst_meta.file_type().is_symlink() || !dst_meta.is_file() {
        return false;
    }
    let Ok(src_meta) = fs::metadata(src) else {
        return false;
    };
    if src_meta.len() != dst_meta.len() {
        return false;
    }
    matches!(
        (src_meta.modified(), dst_meta.modified()),
        (Ok(s_time), Ok(d_time)) if s_time == d_time
    )
}

fn copy_cli_binary(src: &Path, dst: &Path) -> Result<(), std::io::Error> {
    if fs::canonicalize(src).ok() == fs::canonicalize(dst).ok() {
        return Ok(());
    }
    if let Ok(meta) = fs::symlink_metadata(dst) {
        if meta.file_type().is_symlink() {
            let _ = fs::remove_file(dst);
        }
    }
    fs::copy(src, dst)?;
    if let Ok(src_meta) = fs::metadata(src) {
        if let Ok(mtime) = src_meta.modified() {
            if let Ok(file) = fs::OpenOptions::new().write(true).open(dst) {
                let _ = file.set_modified(mtime);
            }
        }
    }
    Ok(())
}

/// Ensure `ROOT/bin/todo(.exe)` points to the real console `todo` CLI (or `current_exe` on Unix)
/// so standalone DMG/AppImage/EXE installs immediately expose the `todo` CLI to AI agents.
fn ensure_cli_binary(home: &Path) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let root = config::app_root(home);
    let bin_dir = root.join("bin");
    let cli_name = if cfg!(windows) { "todo.exe" } else { "todo" };
    let target = bin_dir.join(cli_name);

    let sibling_cli = exe
        .parent()
        .map(|dir| dir.join(cli_name))
        .filter(|p| p.is_file());

    if let Some(src) = sibling_cli {
        if let Err(e) = fs::create_dir_all(&bin_dir) {
            eprintln!("agent-todo: failed to create {}: {e}", bin_dir.display());
            return;
        }
        if !same_file_metadata(&src, &target) {
            if let Err(e) = copy_cli_binary(&src, &target) {
                eprintln!(
                    "agent-todo: failed to install CLI binary to {}: {e}",
                    target.display()
                );
            }
        }
    } else {
        #[cfg(windows)]
        {
            if !target.exists() {
                eprintln!(
                    "agent-todo: warning: console CLI todo.exe not found beside {} and {} does not exist",
                    exe.display(),
                    target.display()
                );
            }
            return;
        }

        #[cfg(not(windows))]
        {
            let already_valid = match fs::symlink_metadata(&target) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    fs::read_link(&target).ok().as_ref() == Some(&exe) && target.exists()
                }
                Ok(meta) if meta.is_file() => same_file_metadata(&exe, &target),
                _ => false,
            };
            if !already_valid {
                if let Err(e) = fs::create_dir_all(&bin_dir) {
                    eprintln!("agent-todo: failed to create {}: {e}", bin_dir.display());
                    return;
                }
                if let Ok(meta) = fs::symlink_metadata(&target) {
                    if meta.file_type().is_symlink() {
                        let _ = fs::remove_file(&target);
                    }
                }
                #[cfg(unix)]
                let symlink_ok = std::os::unix::fs::symlink(&exe, &target).is_ok();
                #[cfg(not(unix))]
                let symlink_ok = false;

                if !symlink_ok {
                    if let Err(e) = copy_cli_binary(&exe, &target) {
                        eprintln!(
                            "agent-todo: failed to install CLI binary to {}: {e}",
                            target.display()
                        );
                    }
                }
            }
        }
    }

    #[cfg(unix)]
    {
        let convenience = root.join("todo");
        let should_link = match fs::symlink_metadata(&convenience) {
            Err(_) => true,
            Ok(meta) if meta.file_type().is_symlink() => !convenience.exists(),
            Ok(meta) if meta.is_file() => fs::read_to_string(&convenience)
                .map(|s| s.contains("skill-sync-todo/sync_helper.py"))
                .unwrap_or(false),
            Ok(_) => false,
        };
        if should_link {
            let _ = fs::remove_file(&convenience);
            let _ = std::os::unix::fs::symlink(Path::new("bin/todo"), &convenience);
        }
    }
}

fn is_wayland_session() -> bool {
    #[cfg(target_os = "linux")]
    {
        std::env::var_os("WAYLAND_DISPLAY").is_some()
            && std::env::var("GDK_BACKEND").ok().as_deref() != Some("x11")
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

fn capabilities_json() -> Value {
    let wayland = is_wayland_session();
    serde_json::json!({
        "always_on_top": !wayland,
        "global_position": !wayland,
    })
}

fn get_or_scan_agents(
    state: &AppState,
    cfg: &config::AppConfig,
    force_refresh: bool,
) -> Vec<AgentInfo> {
    if !force_refresh {
        if let Some(cached) = state.cached_agents.lock().unwrap().clone() {
            return cached;
        }
    }
    let scanned = agents::scan_agents(&state.home, cfg);
    *state.cached_agents.lock().unwrap() = Some(scanned.clone());
    scanned
}

fn build_snapshot_with_board(state: &AppState, board_data: Board) -> Result<Value, String> {
    let prefs = config::load_view_prefs(&state.home);
    let cfg = config::load_config(&state.home)?;
    let agent_list = get_or_scan_agents(state, &cfg, false);
    let wayland = is_wayland_session();
    Ok(serde_json::json!({
        "board": board_data,
        "prefs": prefs,
        "pinned": cfg.ui.always_on_top && !wayland,
        "onboarded": cfg.skills.onboarded,
        "agents": agent_list,
        "capabilities": capabilities_json(),
    }))
}

fn build_snapshot(state: &AppState) -> Result<Value, String> {
    let board_data = board::load_board(&state.home)?;
    build_snapshot_with_board(state, board_data)
}

fn emit_board_updated(app: &AppHandle) {
    let state = app.state::<AppState>();
    if let Ok(snapshot) = build_snapshot(&state) {
        let _ = app.emit("board-updated", &snapshot);
    }
}

fn physical_work_area(monitor: &Monitor) -> (i32, i32, i32, i32, f64) {
    let scale = monitor.scale_factor().max(0.5);
    let wa = monitor.work_area();
    (
        wa.position.x,
        wa.position.y,
        wa.size.width as i32,
        wa.size.height as i32,
        scale,
    )
}

fn default_window_position(window: &WebviewWindow) -> (i32, i32) {
    let monitor = window
        .primary_monitor()
        .ok()
        .flatten()
        .or_else(|| window.available_monitors().ok().and_then(|mut m| m.drain(..).next()));

    if let Some(m) = monitor {
        let (wx, wy, ww, wh, scale) = physical_work_area(&m);
        let right_offset = (DEFAULT_RIGHT_OFFSET as f64 * scale).round() as i32;
        let top_margin = (DEFAULT_TOP_MARGIN as f64 * scale).round() as i32;
        let min_h = (MIN_WINDOW_HEIGHT as f64 * scale).round() as i32;
        let x = (wx + ww - right_offset).max(wx);
        let max_y = (wy + wh - min_h).max(wy);
        let y = (wy + top_margin).clamp(wy, max_y);
        (x, y)
    } else {
        (960, DEFAULT_TOP_MARGIN)
    }
}

fn resolve_initial_position(window: &WebviewWindow, prefs: &ViewPrefs) -> (i32, i32) {
    let Some(saved_x) = prefs.x else {
        return default_window_position(window);
    };
    let saved_y = prefs.y;

    let mut monitors = window.available_monitors().unwrap_or_default();
    if monitors.is_empty() {
        if let Ok(Some(primary)) = window.primary_monitor() {
            monitors.push(primary);
        }
    }
    if monitors.is_empty() {
        return (saved_x, saved_y);
    }

    let areas: Vec<(i32, i32, i32, i32, f64)> = monitors.iter().map(physical_work_area).collect();

    for &(wx, wy, ww, wh, scale) in &areas {
        let win_w = (WINDOW_WIDTH as f64 * scale).round() as i32;
        let min_h = (MIN_WINDOW_HEIGHT as f64 * scale).round() as i32;
        if saved_x >= wx
            && saved_x + win_w <= wx + ww
            && saved_y >= wy
            && saved_y + min_h <= wy + wh
        {
            return (saved_x, saved_y);
        }
    }

    // Saved coordinate is out of bounds on current displays: clamp onto the nearest work area.
    let mut best = (saved_x, saved_y);
    let mut best_dist = i64::MAX;
    for &(wx, wy, ww, wh, scale) in &areas {
        let win_w = (WINDOW_WIDTH as f64 * scale).round() as i32;
        let min_h = (MIN_WINDOW_HEIGHT as f64 * scale).round() as i32;
        let max_x = (wx + ww - win_w).max(wx);
        let max_y = (wy + wh - min_h).max(wy);
        let cx = saved_x.clamp(wx, max_x);
        let cy = saved_y.clamp(wy, max_y);
        let dx = (saved_x - cx) as i64;
        let dy = (saved_y - cy) as i64;
        let dist = dx * dx + dy * dy;
        if dist < best_dist {
            best_dist = dist;
            best = (cx, cy);
        }
    }
    best
}

fn apply_window_level(window: &WebviewWindow, pinned: bool) {
    let _ = window.set_always_on_top(pinned);

    #[cfg(target_os = "macos")]
    {
        if let Ok(ns_win_ptr) = window.ns_window() {
            if !ns_win_ptr.is_null() {
                const K_CG_DESKTOP_ICON_WINDOW_LEVEL_KEY: i32 = 18;
                const NS_FLOATING_WINDOW_LEVEL: isize = 3;
                const CAN_JOIN_ALL_SPACES: usize = 1 << 0;
                const STATIONARY: usize = 1 << 4;
                const IGNORES_CYCLE: usize = 1 << 6;
                const FULL_SCREEN_AUXILIARY: usize = 1 << 8;

                let ns_win = ns_win_ptr as *mut objc2::runtime::AnyObject;
                let level: isize = if pinned {
                    NS_FLOATING_WINDOW_LEVEL
                } else {
                    unsafe { CGWindowLevelForKey(K_CG_DESKTOP_ICON_WINDOW_LEVEL_KEY) as isize + 1 }
                };
                let behavior: usize = if pinned {
                    CAN_JOIN_ALL_SPACES | FULL_SCREEN_AUXILIARY
                } else {
                    CAN_JOIN_ALL_SPACES | STATIONARY | IGNORES_CYCLE
                };

                unsafe {
                    let _: () = objc2::msg_send![ns_win, setLevel: level];
                    let _: () = objc2::msg_send![ns_win, setCollectionBehavior: behavior];
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, HWND_BOTTOM,
            SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        };

        if let Ok(hwnd_raw) = window.hwnd() {
            let hwnd = hwnd_raw.0 as HWND;
            unsafe {
                let mut ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                ex_style |= WS_EX_TOOLWINDOW as isize;
                if pinned {
                    ex_style &= !(WS_EX_NOACTIVATE as isize);
                } else {
                    ex_style |= WS_EX_NOACTIVATE as isize;
                }
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style);

                if !pinned {
                    SetWindowPos(
                        hwnd,
                        HWND_BOTTOM,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        let _ = window.set_skip_taskbar(true);
    }
}

fn open_with_system(target: &Path) {
    #[cfg(target_os = "macos")]
    let _ = Command::new("open").arg(target).spawn();

    #[cfg(target_os = "linux")]
    let _ = Command::new("xdg-open").arg(target).spawn();

    #[cfg(target_os = "windows")]
    let _ = Command::new("explorer").arg(target).spawn();
}

#[tauri::command]
fn get_snapshot(state: State<'_, AppState>) -> Result<Value, String> {
    build_snapshot(&state)
}

#[tauri::command]
fn set_task_done(
    state: State<'_, AppState>,
    id: String,
    done: bool,
) -> Result<Value, String> {
    *state.suppress_watcher_until.lock().unwrap() =
        Some(Instant::now() + Duration::from_millis(800));
    let updated_board = board::set_done(&state.home, &id, Some(done))?;
    build_snapshot_with_board(&state, updated_board)
}

#[tauri::command]
fn preview_delete_project(
    state: State<'_, AppState>,
    key: String,
) -> Result<DeletePreview, String> {
    board::deletion_preview(&state.home, &key)
}

#[tauri::command]
fn confirm_delete_project(
    state: State<'_, AppState>,
    key: String,
    token: String,
) -> Result<Value, String> {
    *state.suppress_watcher_until.lock().unwrap() =
        Some(Instant::now() + Duration::from_millis(800));
    let updated_board = board::delete_project(&state.home, &key, &token)?;
    build_snapshot_with_board(&state, updated_board)
}

#[tauri::command]
fn save_prefs(state: State<'_, AppState>, mut prefs: ViewPrefs) -> Result<(), String> {
    let existing = config::load_view_prefs(&state.home);
    let current_pos = *state.last_pos.lock().unwrap();

    if let Some((cx, cy)) = current_pos {
        prefs.x = Some(cx);
        prefs.y = cy;
    } else if prefs.x.is_none() && existing.x.is_some() {
        prefs.x = existing.x;
        prefs.y = existing.y;
    }

    if prefs.theme >= 5 {
        prefs.theme = 0;
    }
    if let Some(h) = prefs.height {
        prefs.height = Some(h.clamp(MIN_WINDOW_HEIGHT as i32, MAX_WINDOW_HEIGHT as i32));
    }

    config::save_view_prefs(&state.home, &prefs)
}

#[tauri::command]
fn set_pinned(
    state: State<'_, AppState>,
    window: WebviewWindow,
    pinned: bool,
) -> Result<bool, String> {
    if is_wayland_session() {
        return Err(
            "当前 Wayland 会话不支持应用自控置顶，可通过系统窗口菜单设置".to_string()
        );
    }
    apply_window_level(&window, pinned);
    let mut cfg = config::load_config(&state.home)?;
    cfg.ui.always_on_top = pinned;
    config::save_config(&state.home, &cfg)?;
    Ok(pinned)
}

#[tauri::command]
fn scan_agents(state: State<'_, AppState>) -> Result<Vec<AgentInfo>, String> {
    let cfg = config::load_config(&state.home)?;
    Ok(get_or_scan_agents(&state, &cfg, true))
}

#[tauri::command]
fn apply_agents(
    state: State<'_, AppState>,
    window: WebviewWindow,
    selected_ids: Vec<String>,
) -> Result<Value, String> {
    let mut cfg = config::load_config(&state.home)?;
    let applied_agents = agents::apply_agents(&state.home, &mut cfg, &selected_ids)?;
    *state.cached_agents.lock().unwrap() = Some(applied_agents.clone());
    apply_window_level(&window, cfg.ui.always_on_top);
    let board_data = board::load_board(&state.home)?;
    let prefs = config::load_view_prefs(&state.home);

    let wayland = is_wayland_session();

    Ok(serde_json::json!({
        "applied": selected_ids.len(),
        "agents": applied_agents,
        "board": board_data,
        "prefs": prefs,
        "pinned": cfg.ui.always_on_top && !wayland,
        "onboarded": true,
        "capabilities": capabilities_json(),
    }))
}

#[tauri::command]
fn set_window_height(
    state: State<'_, AppState>,
    window: WebviewWindow,
    height: u32,
) -> Result<(), String> {
    let h = height.clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT);
    {
        let mut last = state.last_height.lock().unwrap();
        if *last == Some(h) {
            return Ok(());
        }
        *last = Some(h);
    }
    window
        .set_size(LogicalSize::new(WINDOW_WIDTH as f64, h as f64))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn start_window_drag(window: WebviewWindow) -> Result<(), String> {
    window.start_dragging().map_err(|e| e.to_string())
}

#[tauri::command]
fn start_height_resize(
    app: AppHandle,
    state: State<'_, AppState>,
    window: WebviewWindow,
) -> Result<(), String> {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (&app, &state);
        let dir = serde_json::from_str("\"South\"").map_err(|e| e.to_string())?;
        window
            .as_ref()
            .window()
            .start_resize_dragging(dir)
            .map_err(|e| e.to_string())
    }

    #[cfg(target_os = "macos")]
    {
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};
        use objc2_foundation::{NSPoint, NSRect, NSSize};

        if state.resizing.swap(true, Ordering::SeqCst) {
            return Ok(());
        }

        let (init_tx, init_rx) = mpsc::sync_channel::<Result<(usize, f64, f64, f64, f64, f64), String>>(1);
        let init_win = window.clone();
        if let Err(e) = window.run_on_main_thread(move || {
            let res = (|| {
                let ns_win_ptr = init_win.ns_window().map_err(|e| e.to_string())?;
                if ns_win_ptr.is_null() {
                    return Err("Missing NSWindow".to_string());
                }
                let ns_win = ns_win_ptr as *mut AnyObject;
                unsafe {
                    let frame: NSRect = msg_send![ns_win, frame];
                    let mouse: NSPoint = msg_send![class!(NSEvent), mouseLocation];
                    let screen: *mut AnyObject = msg_send![ns_win, screen];
                    let min_screen_y = if !screen.is_null() {
                        let vf: NSRect = msg_send![screen, visibleFrame];
                        vf.origin.y
                    } else {
                        -10000.0
                    };
                    let top_y = frame.origin.y + frame.size.height;
                    Ok((
                        ns_win_ptr as usize,
                        frame.origin.x,
                        top_y,
                        frame.size.height,
                        mouse.y,
                        min_screen_y,
                    ))
                }
            })();
            let _ = init_tx.send(res);
        }) {
            state.resizing.store(false, Ordering::SeqCst);
            return Err(e.to_string());
        }

        let (ns_win_addr, origin_x, top_y, start_h, start_mouse_y, min_screen_y) =
            match init_rx.recv() {
                Ok(Ok(vals)) => vals,
                Ok(Err(e)) => {
                    state.resizing.store(false, Ordering::SeqCst);
                    return Err(e);
                }
                Err(_) => {
                    state.resizing.store(false, Ordering::SeqCst);
                    return Err("Failed to read window geometry".to_string());
                }
            };

        let home = state.home.clone();
        let app_handle = app.clone();
        std::thread::spawn(move || {
            let mut final_h = start_h.round().clamp(170.0, MAX_WINDOW_HEIGHT as f64) as u32;
            loop {
                std::thread::sleep(Duration::from_millis(16));
                let (tick_tx, tick_rx) = mpsc::sync_channel::<(bool, u32)>(1);
                let step_app = app_handle.clone();
                if step_app
                    .run_on_main_thread(move || {
                        let ns_win = ns_win_addr as *mut AnyObject;
                        unsafe {
                            let buttons: usize = msg_send![class!(NSEvent), pressedMouseButtons];
                            let cur_mouse: NSPoint = msg_send![class!(NSEvent), mouseLocation];
                            let delta = start_mouse_y - cur_mouse.y;
                            let max_h = (top_y - min_screen_y).clamp(170.0, MAX_WINDOW_HEIGHT as f64);
                            let new_h = (start_h + delta).clamp(170.0, max_h).round();
                            let cur_frame: NSRect = msg_send![ns_win, frame];
                            if (cur_frame.size.height - new_h).abs() >= 0.5 {
                                let new_frame = NSRect::new(
                                    NSPoint::new(origin_x, top_y - new_h),
                                    NSSize::new(WINDOW_WIDTH as f64, new_h),
                                );
                                let _: () = msg_send![ns_win, setFrame: new_frame, display: true];
                            }
                            let _ = tick_tx.send(((buttons & 1) != 0, new_h as u32));
                        }
                    })
                    .is_err()
                {
                    break;
                }

                match tick_rx.recv() {
                    Ok((pressed, h)) => {
                        final_h = h;
                        if !pressed {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }

            {
                let st = app_handle.state::<AppState>();
                *st.last_height.lock().unwrap() = Some(final_h);
                st.resizing.store(false, Ordering::SeqCst);
            }
            let mut prefs = config::load_view_prefs(&home);
            prefs.height = Some(final_h as i32);
            let _ = config::save_view_prefs(&home, &prefs);
        });

        Ok(())
    }
}

#[tauri::command]
fn reset_auto_height(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let mut prefs = config::load_view_prefs(&state.home);
    prefs.height = None;
    config::save_view_prefs(&state.home, &prefs)?;
    emit_board_updated(&app);
    Ok(())
}

fn spawn_position_debouncer(home: PathBuf) -> mpsc::Sender<(i32, i32)> {
    let (tx, rx) = mpsc::channel::<(i32, i32)>();
    std::thread::spawn(move || {
        while let Ok((mut lx, mut ly)) = rx.recv() {
            loop {
                match rx.recv_timeout(Duration::from_millis(200)) {
                    Ok((nx, ny)) => {
                        lx = nx;
                        ly = ny;
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => break,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
            let mut prefs = config::load_view_prefs(&home);
            prefs.x = Some(lx);
            prefs.y = ly;
            let _ = config::save_view_prefs(&home, &prefs);
        }
    });
    tx
}

fn is_board_json_event(event: &notify::Event) -> bool {
    if matches!(event.kind, EventKind::Access(_)) {
        return false;
    }
    event
        .paths
        .iter()
        .any(|p| p.file_name().and_then(|n| n.to_str()) == Some("board.json"))
}

fn spawn_board_watcher(app: AppHandle, home: PathBuf) {
    std::thread::spawn(move || {
        let data_dir = match config::resolve_data_dir(&home) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("agent-todo: failed to resolve data_dir for watcher: {e}");
                return;
            }
        };
        let _ = fs::create_dir_all(&data_dir);

        let (tx, rx) = mpsc::channel();
        let mut watcher: RecommendedWatcher = match notify::recommended_watcher(move |res| {
            if let Ok(event) = res {
                if is_board_json_event(&event) {
                    let _ = tx.send(());
                }
            }
        }) {
            Ok(w) => w,
            Err(e) => {
                eprintln!("agent-todo: failed to start file watcher: {e}");
                return;
            }
        };

        if let Err(e) = watcher.watch(&data_dir, RecursiveMode::NonRecursive) {
            eprintln!("agent-todo: failed to watch {}: {e}", data_dir.display());
            return;
        }

        while rx.recv().is_ok() {
            let start = Instant::now();
            while start.elapsed() < Duration::from_millis(600) {
                match rx.recv_timeout(Duration::from_millis(150)) {
                    Ok(()) => continue,
                    Err(mpsc::RecvTimeoutError::Timeout) => break,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
            let suppressed = app
                .state::<AppState>()
                .suppress_watcher_until
                .lock()
                .unwrap()
                .map(|until| Instant::now() < until)
                .unwrap_or(false);
            if suppressed {
                continue;
            }
            emit_board_updated(&app);
        }
    });
}

fn spawn_ssh_sync_loop(app: AppHandle, home: PathBuf) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(2));
        loop {
            let cfg = config::load_config(&home).unwrap_or_default();
            if cfg.sync.peer.trim().is_empty() {
                std::thread::sleep(Duration::from_secs(5));
                continue;
            }

            if board::ssh_exchange(&home).is_ok() {
                emit_board_updated(&app);
            }
            let wait_secs = cfg.sync.interval_sec.max(10);
            std::thread::sleep(Duration::from_secs(wait_secs));
        }
    });
}

fn setup_tray(app: &tauri::App) -> tauri::Result<()> {
    let toggle_item =
        MenuItem::with_id(app, MENU_TOGGLE_PIN, "显示 / 置顶切换", true, None::<&str>)?;
    let reset_item =
        MenuItem::with_id(app, MENU_RESET_POS, "重置窗口位置", true, None::<&str>)?;
    let agents_item =
        MenuItem::with_id(app, MENU_MANAGE_AGENTS, "管理接入的 Agent…", true, None::<&str>)?;
    let sync_item =
        MenuItem::with_id(app, MENU_SYNC_NOW, "立即双机同步", true, None::<&str>)?;
    let config_item = MenuItem::with_id(
        app,
        MENU_OPEN_CONFIG,
        "打开配置文件 (config.json)",
        true,
        None::<&str>,
    )?;
    let data_item =
        MenuItem::with_id(app, MENU_OPEN_DATA, "打开数据目录", true, None::<&str>)?;
    let quit_item =
        MenuItem::with_id(app, MENU_QUIT, "退出 AgentTodo", true, None::<&str>)?;

    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let sep3 = PredefinedMenuItem::separator(app)?;

    let menu = Menu::with_items(
        app,
        &[
            &toggle_item,
            &reset_item,
            &sep1,
            &agents_item,
            &sync_item,
            &sep2,
            &config_item,
            &data_item,
            &sep3,
            &quit_item,
        ],
    )?;

    let icon = tauri::image::Image::from_bytes(TRAY_ICON_BYTES)?;

    TrayIconBuilder::with_id("agent-todo-tray")
        .icon_templated(icon)
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| {
            let state = app.state::<AppState>();
            let home = state.home.clone();

            match event.id().as_ref() {
                MENU_TOGGLE_PIN => {
                    if let Some(window) = app.get_webview_window("main") {
                        let _ = window.show();
                        let _ = window.unminimize();
                        if is_wayland_session() {
                            let _ = window.set_focus();
                        } else if let Ok(mut cfg) = config::load_config(&home) {
                            let next = !cfg.ui.always_on_top;
                            cfg.ui.always_on_top = next;
                            apply_window_level(&window, next);
                            let _ = config::save_config(&home, &cfg);
                            if next {
                                let _ = window.set_focus();
                            }
                            emit_board_updated(app);
                        }
                    }
                }
                MENU_RESET_POS => {
                    if let Some(window) = app.get_webview_window("main") {
                        let (x, y) = default_window_position(&window);
                        {
                            *state.last_pos.lock().unwrap() = Some((x, y));
                        }
                        let _ = window.show();
                        let _ = window.unminimize();
                        let _ = window.set_position(PhysicalPosition::new(x, y));
                        let mut prefs = config::load_view_prefs(&home);
                        prefs.x = Some(x);
                        prefs.y = y;
                        let _ = config::save_view_prefs(&home, &prefs);
                    }
                }
                MENU_MANAGE_AGENTS => {
                    if let Some(window) = app.get_webview_window("main") {
                        let _ = window.show();
                        let _ = window.unminimize();
                        let _ = window.set_focus();
                    }
                    let agent_list = config::load_config(&home)
                        .map(|cfg| get_or_scan_agents(&state, &cfg, true))
                        .unwrap_or_default();
                    let _ = app.emit("open-agents-modal", &agent_list);
                }
                MENU_SYNC_NOW => {
                    let app_clone = app.clone();
                    std::thread::spawn(move || {
                        if let Ok(cfg) = config::load_config(&home) {
                            if !cfg.sync.peer.trim().is_empty()
                                && board::ssh_exchange(&home).is_ok()
                            {
                                emit_board_updated(&app_clone);
                            }
                        }
                    });
                }
                MENU_OPEN_CONFIG => {
                    open_with_system(&config::config_path(&home));
                }
                MENU_OPEN_DATA => {
                    let data_dir = config::resolve_data_dir(&home)
                        .unwrap_or_else(|_| config::app_root(&home).join("data"));
                    open_with_system(&data_dir);
                }
                MENU_QUIT => {
                    app.exit(0);
                }
                _ => {}
            }
        })
        .build(app)?;

    Ok(())
}

fn acquire_instance_lock(home: &Path) -> Option<fs::File> {
    let state_dir = config::app_root(home).join("state");
    let _ = fs::create_dir_all(&state_dir);
    let lock_path = state_dir.join("app.lock");
    let file = fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(&lock_path)
        .ok()?;
    file.try_lock_exclusive().ok()?;
    Some(file)
}

pub fn run_app() {
    let home = config::user_home();
    let initial_cfg = match config::ensure_initialized(&home) {
        Ok(cfg) => cfg,
        Err(e) => {
            eprintln!("agent-todo: initialization error: {e}");
            config::AppConfig::default()
        }
    };
    let Some(instance_lock) = acquire_instance_lock(&home) else {
        return;
    };
    ensure_cli_binary(&home);

    let pos_tx = spawn_position_debouncer(home.clone());

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .manage(AppState {
            home: home.clone(),
            last_pos: Mutex::new(None),
            last_height: Mutex::new(None),
            resizing: AtomicBool::new(false),
            pos_tx: Mutex::new(Some(pos_tx)),
            cached_agents: Mutex::new(None),
            suppress_watcher_until: Mutex::new(None),
            _instance_lock: Some(instance_lock),
        })
        .invoke_handler(tauri::generate_handler![
            get_snapshot,
            set_task_done,
            preview_delete_project,
            confirm_delete_project,
            save_prefs,
            set_pinned,
            scan_agents,
            apply_agents,
            set_window_height,
            start_window_drag,
            start_height_resize,
            reset_auto_height,
        ])
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            if let Some(window) = app.get_webview_window("main") {
                let prefs = config::load_view_prefs(&home);
                let (x, y) = resolve_initial_position(&window, &prefs);
                {
                    let state = app.state::<AppState>();
                    *state.last_pos.lock().unwrap() = Some((x, y));
                }
                let _ = window.set_position(PhysicalPosition::new(x, y));

                if let Some(h) = prefs.height {
                    if !prefs.folded {
                        let clamped = (h.max(MIN_WINDOW_HEIGHT as i32) as u32)
                            .clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT);
                        *app.state::<AppState>().last_height.lock().unwrap() = Some(clamped);
                        let _ = window
                            .set_size(LogicalSize::new(WINDOW_WIDTH as f64, clamped as f64));
                    }
                }

                #[cfg(target_os = "macos")]
                {
                    use tauri::window::{Effect, EffectState, EffectsBuilder};
                    let _ = window.set_shadow(true);
                    let _ = window.set_effects(
                        EffectsBuilder::new()
                            .effect(Effect::Popover)
                            .state(EffectState::Active)
                            .radius(14.0)
                            .build(),
                    );
                }

                // Float above open windows during first-run onboarding so the wizard is immediately visible.
                apply_window_level(&window, initial_cfg.ui.always_on_top || !initial_cfg.skills.onboarded);
            }

            setup_tray(app)?;
            spawn_board_watcher(app.handle().clone(), home.clone());
            spawn_ssh_sync_loop(app.handle().clone(), home);
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            match event {
                WindowEvent::Moved(pos) => {
                    if window.is_minimized().unwrap_or(false)
                        || !window.is_visible().unwrap_or(true)
                    {
                        return;
                    }
                    let state = window.state::<AppState>();
                    if state.resizing.load(Ordering::Relaxed) {
                        return;
                    }
                    let px = pos.x;
                    let py = pos.y;
                    *state.last_pos.lock().unwrap() = Some((px, py));
                    let tx = state.pos_tx.lock().unwrap().clone();
                    if let Some(tx) = tx {
                        let _ = tx.send((px, py));
                    }
                }
                WindowEvent::Resized(size) => {
                    let scale = window.scale_factor().unwrap_or(1.0).max(0.5);
                    let lh = (size.height as f64 / scale).round() as u32;
                    let state = window.state::<AppState>();
                    *state.last_height.lock().unwrap() = Some(lh);
                }
                WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    let _ = window.hide();
                }
                _ => {}
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building AgentTodo Tauri application");

    app.run(|_, _| {});
}
