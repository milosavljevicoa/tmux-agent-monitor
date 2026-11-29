//! Thin wrapper around the `tmux` CLI. We shell out via `std::process::Command`
//! (the `-F` format string is the stable interface) rather than use a crate.
//!
//! Parity with `cm_tmux` resolution in `scripts/lib.sh` and `get_tmux_option`
//! in `scripts/helpers.sh`. Wrappers return `Option`/`Result` and never panic,
//! so hooks and the TUI stay silent and non-fatal when no tmux is available.

use std::path::Path;
use std::process::Command;

/// The canonical per-pane collect format (spec 02). Fields, tab-separated:
/// command, pane id, session, window index, window name, pane title.
pub const COLLECT_FORMAT: &str =
    "#{pane_current_command}\t#{pane_id}\t#{session_name}\t#{window_index}\t#{window_name}\t#{pane_title}";

/// Resolve the tmux binary: `tmux` on PATH → `/opt/homebrew/bin/tmux` →
/// `/usr/local/bin/tmux`. Returns `None` if none resolve. Mirrors `cm_tmux`.
fn tmux_bin() -> Option<String> {
    // `tmux` via PATH: probe with `tmux -V` to emulate `command -v tmux`.
    if Command::new("tmux")
        .arg("-V")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
    {
        return Some("tmux".to_string());
    }
    for p in ["/opt/homebrew/bin/tmux", "/usr/local/bin/tmux"] {
        if Path::new(p).is_file() {
            return Some(p.to_string());
        }
    }
    None
}

/// A `Command` for the resolved tmux binary, or `None` when tmux is absent.
pub fn tmux() -> Option<Command> {
    tmux_bin().map(Command::new)
}

/// Run a tmux invocation and return its stdout as a `String` on success.
/// Any failure (no tmux, non-zero exit, decode error) → `None`.
fn run(args: &[&str]) -> Option<String> {
    let mut cmd = tmux()?;
    let out = cmd.args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()
}

/// Run `list-panes -a -F <fmt>` and return stdout lines (without trailing
/// newlines). `None` if tmux is unavailable or the call fails.
pub fn list_panes(fmt: &str) -> Option<Vec<String>> {
    let out = run(&["list-panes", "-a", "-F", fmt])?;
    Some(out.lines().map(|s| s.to_string()).collect())
}

/// `display-message -p -t <target> <fmt>`. Returns the single-line result
/// (trailing newline trimmed).
pub fn display_message(target: &str, fmt: &str) -> Option<String> {
    let out = run(&["display-message", "-p", "-t", target, fmt])?;
    Some(out.trim_end_matches('\n').to_string())
}

/// `list-clients -F '#{client_activity} #{client_name}'` — raw stdout lines.
pub fn list_clients() -> Option<Vec<String>> {
    let out = run(&["list-clients", "-F", "#{client_activity} #{client_name}"])?;
    Some(out.lines().map(|s| s.to_string()).collect())
}

/// `switch-client -t <target>`, optionally pinned to a client with `-c`.
pub fn switch_client(client: Option<&str>, target: &str) -> bool {
    let mut args = vec!["switch-client"];
    if let Some(c) = client {
        args.push("-c");
        args.push(c);
    }
    args.push("-t");
    args.push(target);
    run(&args).is_some()
}

/// `select-pane -t <target>`.
pub fn select_pane(target: &str) -> bool {
    run(&["select-pane", "-t", target]).is_some()
}

/// Parity with `get_tmux_option`: `show-option -gqv <opt>`; a non-empty stdout
/// wins, else `default`.
pub fn show_option(opt: &str, default: &str) -> String {
    match run(&["show-option", "-gqv", opt]) {
        Some(v) => {
            let v = v.trim_end_matches('\n');
            if v.is_empty() {
                default.to_string()
            } else {
                v.to_string()
            }
        }
        None => default.to_string(),
    }
}

/// `set-hook -gpa pane-focus-in <command>` (append, never clobber). Spec 03.
pub fn set_hook(event: &str, command: &str) -> bool {
    run(&["set-hook", "-gpa", event, command]).is_some()
}

/// `show-hooks -gp` — raw stdout (empty string if tmux is unavailable). Spec 03.
pub fn show_hooks() -> String {
    run(&["show-hooks", "-gp"]).unwrap_or_default()
}
