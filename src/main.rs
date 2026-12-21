#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::ffi::OsString;
use std::process;

fn is_known_cli_subcommand(arg: &str) -> bool {
    matches!(
        arg,
        "show"
            | "export"
            | "list"
            | "archive-completed"
            | "archive-demos"
            | "restore"
            | "remove-demos"
            | "toggle"
            | "set-done"
            | "preview-delete"
            | "delete-project"
            | "upsert"
            | "receive"
            | "sync"
            | "sync-daemon"
            | "init"
            | "agents"
            | "pair"
            | "config"
            | "uninstall"
            | "--help"
            | "-h"
            | "--version"
            | "-V"
    )
}

fn run_forwarded_cli(args: Vec<OsString>) -> ! {
    match agent_todo::cli::run_cli_from(args) {
        Ok(Some(out)) => {
            println!("{out}");
            process::exit(0);
        }
        Ok(None) => process::exit(0),
        Err(e) => {
            eprintln!("sync-todo: {e}");
            process::exit(1);
        }
    }
}

fn is_invoked_as_todo(prog: Option<&OsString>) -> bool {
    let Some(path) = prog.map(std::path::Path::new) else {
        return false;
    };
    matches!(
        path.file_stem().and_then(|s| s.to_str()),
        Some("todo") | Some("TODO")
    )
}

fn main() {
    let args: Vec<OsString> = std::env::args_os().collect();
    if is_invoked_as_todo(args.first()) {
        agent_todo::cli::main_entry();
    }
    if let Some(first) = args.get(1).and_then(|s| s.to_str()) {
        if first == "cli" {
            let mut forwarded = Vec::with_capacity(args.len().saturating_sub(1));
            if let Some(prog) = args.first() {
                forwarded.push(prog.clone());
            }
            forwarded.extend(args.iter().skip(2).cloned());
            run_forwarded_cli(forwarded);
        }
        if is_known_cli_subcommand(first) {
            agent_todo::cli::main_entry();
        }
    }

    agent_todo::gui::run_app();
}
