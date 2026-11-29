//! Write/integration path: short-lived subcommands invoked by Claude Code hooks
//! and the tmux pane-focus-in hook, plus the `settings.json` installers.
//!
//! Parity with the bash scripts `scripts/state.sh`, `scripts/notify.sh`,
//! `cm_install_focus_hook`/`cm_is_focused` in `scripts/lib.sh`, and
//! `hooks/install.sh` / `hooks/uninstall.sh` — with the Level-1 simplifications
//! from spec 03: notifications drop debounce and click-to-jump, and
//! `@agent_monitor_notify_done` is gone. Focus-suppression is kept.
//!
//! ## Public surface (spec 04 wires these to subcommands)
//! - `run_working()`            — `hook working`  (UserPromptSubmit)
//! - `seen(pane_id)`            — `hook seen <pane_id>` (tmux focus hook)
//! - `notify(event)`           — `notify attention|done` (Stop/Notification/…)
//! - `install_focus_hook()`     — register the tmux pane-focus-in hook (TUI calls it)
//! - `install_hooks(prune)`     — write our Claude hooks into settings.json
//! - `uninstall_hooks()`        — remove our Claude hooks from settings.json
//! - `restore(backup)`          — `uninstall --restore <backup>`
//!
//! Pure, unit-tested helpers kept separate from I/O:
//! - `reclassify(event, message)` — the "waiting for your input" rule
//! - `transform_install(&mut Value, exe, prune)` — settings.json install edit
//! - `transform_uninstall(&mut Value)` — settings.json uninstall edit

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Value};

use crate::config;
use crate::state;
use crate::tmux;

/// The inert marker embedded in every command we add, used by the idempotent
/// clean + uninstall to match our own entries. Mirrors the bash `# tmux-agent-monitor`.
const MARKER: &str = "tmux-agent-monitor";

// --- hook stamping (parity with state.sh) ------------------------------------

/// `hook working` — from the UserPromptSubmit hook. Reads `$TMUX_PANE`; if empty,
/// does nothing. Stamps state=working, unseen=0, ts=now.
pub fn run_working() {
    let Some(pane) = tmux_pane() else { return };
    state::set_working(&pane);
}

/// `hook seen <pane_id>` — from the tmux pane-focus-in hook. Clears the unseen
/// badge for the given pane. The pane id is the argument (not `$TMUX_PANE`).
pub fn seen(pane_id: &str) {
    if pane_id.is_empty() {
        return;
    }
    state::set_seen(pane_id);
}

/// `$TMUX_PANE` from the environment, or `None` when empty/unset.
fn tmux_pane() -> Option<String> {
    std::env::var("TMUX_PANE").ok().filter(|p| !p.is_empty())
}

// --- notify (parity with notify.sh, Level-1 simplified) ----------------------

/// The "waiting for your input" reclassify rule (pure, testable).
///
/// Claude's Notification hook fires both for genuine permission prompts (true
/// attention) and for the idle "waiting for your input" message ~60s after a
/// turn ends. The latter is not attention — the agent already finished — so
/// re-classify it as `done`. Everything else passes through unchanged.
pub fn reclassify<'a>(event: &'a str, message: &str) -> &'a str {
    if event == "attention" && message.contains("waiting for your input") {
        "done"
    } else {
        event
    }
}

/// `notify <attention|done>` — reads `$TMUX_PANE` (nothing to do if empty),
/// reads the Claude hook JSON from stdin (best-effort) for `.message`, applies
/// the reclassify rule, stamps authoritative state, then fires a minimal,
/// focus-aware desktop notification gated on `@agent_monitor_notify`.
pub fn notify(event: &str) {
    let Some(pane) = tmux_pane() else { return };
    let message = read_stdin_message();
    let event = reclassify(event, &message);

    // 1) stamp authoritative state
    match event {
        "attention" => state::set_attention(&pane),
        "done" => state::set_done(&pane),
        _ => return,
    }

    // 2) master-switch gate
    if tmux::show_option("@agent_monitor_notify", "on") != "on" {
        return;
    }

    // 3) focus-suppression: don't notify a pane you're already looking at.
    if is_focused(&pane) {
        return;
    }

    // 4) compose + dispatch (one-shot, minimal)
    let loc = tmux::display_message(&pane, "#{session_name}:#{window_name}").unwrap_or_default();
    let agent = tmux::display_message(&pane, "#{pane_current_command}").unwrap_or_default();
    let label = if agent.is_empty() { "Agent" } else { &agent };

    let (title, body) = match event {
        "attention" => {
            let mut body = loc.clone();
            if !message.is_empty() {
                body.push_str(" — ");
                body.push_str(&message);
            }
            (format!("⚠ {label} needs you"), body)
        }
        "done" => (format!("✓ {label} done"), loc.clone()),
        _ => return,
    };

    dispatch(&title, &body);
}

/// Read the Claude hook JSON from stdin (best-effort) and extract `.message`.
/// Any read/parse failure yields an empty string.
fn read_stdin_message() -> String {
    let mut buf = String::new();
    if std::io::stdin().read_to_string(&mut buf).is_err() {
        return String::new();
    }
    serde_json::from_str::<Value>(&buf)
        .ok()
        .as_ref()
        .and_then(|v| v.get("message"))
        .and_then(|m| m.as_str())
        .unwrap_or_default()
        .to_string()
}

/// Parity with `cm_is_focused`: the pane is the active pane of the active window
/// of an attached session when the flags match `11[1-9]*`. A failed/empty
/// display-message is treated as not-focused (non-fatal).
fn is_focused(pane: &str) -> bool {
    let flags = match tmux::display_message(pane, "#{pane_active}#{window_active}#{session_attached}")
    {
        Some(f) => f,
        None => return false,
    };
    focus_flags_match(&flags)
}

/// Match the bash `11[1-9]*` glob: active pane, active window, and at least one
/// attached session.
fn focus_flags_match(flags: &str) -> bool {
    let bytes = flags.as_bytes();
    bytes.len() >= 3 && bytes[0] == b'1' && bytes[1] == b'1' && matches!(bytes[2], b'1'..=b'9')
}

/// Fire exactly one desktop notification via the first available backend.
/// Minimal (Level-1): plain title + message, no click-to-jump.
fn dispatch(title: &str, body: &str) {
    if have("terminal-notifier") {
        let _ = Command::new("terminal-notifier")
            .args(["-title", title, "-message", body, "-sound", "Glass"])
            .status();
    } else if have("osascript") {
        let script = format!(
            "display notification \"{}\" with title \"{}\"",
            escape_dq(body),
            escape_dq(title),
        );
        let _ = Command::new("osascript").args(["-e", &script]).status();
    } else if have("notify-send") {
        let _ = Command::new("notify-send").args([title, body]).status();
    } else {
        // Fallback: a tmux status-line message.
        if let Some(mut cmd) = tmux::tmux() {
            let _ = cmd
                .args(["display-message", &format!("{title}: {body}")])
                .status();
        }
    }
}

/// Backslash-escape embedded double quotes for AppleScript string literals.
fn escape_dq(s: &str) -> String {
    s.replace('"', "\\\"")
}

/// `command -v <name>` equivalent: probe PATH for an executable.
fn have(cmd: &str) -> bool {
    let Ok(path) = std::env::var("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|dir| {
        let p = dir.join(cmd);
        p.is_file() && is_executable(&p)
    })
}

#[cfg(unix)]
fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(p)
        .map(|m| m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(_p: &Path) -> bool {
    true
}

// --- focus hook registration (parity with cm_install_focus_hook) -------------

/// Register the tmux pane-focus-in hook that clears a pane's unseen badge when
/// you focus it. Called by the TUI at startup. Non-fatal: returns quietly if no
/// tmux server is running. Deduped on the `tmux-agent-monitor` marker and
/// appended (`-gpa`) so a user's own hook is never clobbered.
pub fn install_focus_hook() {
    if tmux::tmux().is_none() {
        return;
    }
    if tmux::show_hooks().contains(MARKER) {
        return;
    }
    let Some(exe) = current_exe_string() else {
        return;
    };
    let command = format!("run-shell -b \"{exe} hook seen '#{{pane_id}}' # {MARKER}\"");
    tmux::set_hook("pane-focus-in", &command);
}

/// This binary's absolute path as a string, for embedding in hook commands.
fn current_exe_string() -> Option<String> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.to_str().map(|s| s.to_string()))
}

// --- settings.json installers (parity with hooks/install.sh, no jq) ----------

/// `${CLAUDE_CONFIG_DIR:-$HOME/.claude}/settings.json`.
fn settings_path() -> PathBuf {
    let dir = std::env::var(config::ENV_CLAUDE_CONFIG_DIR)
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            let home = std::env::var("HOME").unwrap_or_default();
            PathBuf::from(home).join(".claude")
        });
    dir.join("settings.json")
}

/// Backup filename: `settings.json.ccmon-backup.<YYYYmmddHHMMSS>`.
fn backup_name(settings: &Path) -> PathBuf {
    let stamp = timestamp();
    let mut name = settings.as_os_str().to_os_string();
    name.push(format!(".ccmon-backup.{stamp}"));
    PathBuf::from(name)
}

/// Local-time `date +%Y%m%d%H%M%S`, via the `date` CLI for parity; falls back to
/// unix seconds if `date` is unavailable.
fn timestamp() -> String {
    Command::new("date")
        .args(["+%Y%m%d%H%M%S"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| state::now().to_string())
}

/// `install-hooks` — edit settings.json to add our four Claude hooks. Backs up
/// first, preserves unrelated keys/hooks, idempotent, atomic write.
pub fn install_hooks(prune_noisy: bool) -> std::io::Result<()> {
    let settings = settings_path();
    if let Some(parent) = settings.parent() {
        fs::create_dir_all(parent)?;
    }
    if !settings.exists() {
        fs::write(&settings, "{}\n")?;
    }

    // Back up before writing.
    let backup = backup_name(&settings);
    fs::copy(&settings, &backup)?;

    let mut value: Value = serde_json::from_slice(&fs::read(&settings)?).unwrap_or_else(|_| json!({}));
    let exe = current_exe_string().unwrap_or_else(|| "agent-monitor".to_string());
    transform_install(&mut value, &exe, prune_noisy);

    write_atomic(&settings, &value)
}

/// `uninstall-hooks` — remove only our marked entries, drop empty hook groups,
/// leave everything else intact. Atomic write.
pub fn uninstall_hooks() -> std::io::Result<()> {
    let settings = settings_path();
    if !settings.exists() {
        return Ok(());
    }
    let mut value: Value = serde_json::from_slice(&fs::read(&settings)?).unwrap_or_else(|_| json!({}));
    transform_uninstall(&mut value);
    write_atomic(&settings, &value)
}

/// `uninstall-hooks --restore <backup>` — copy the backup over settings.json.
pub fn restore(backup: &Path) -> std::io::Result<()> {
    if !backup.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("backup not found: {}", backup.display()),
        ));
    }
    let settings = settings_path();
    if let Some(parent) = settings.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(backup, &settings)?;
    Ok(())
}

/// Serialize and write atomically (temp file in the same dir + rename).
fn write_atomic(settings: &Path, value: &Value) -> std::io::Result<()> {
    // Validate by serializing cleanly first.
    let mut json = serde_json::to_string_pretty(value)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    json.push('\n');

    let tmp = {
        let mut name = settings.as_os_str().to_os_string();
        name.push(format!(".ccmon.tmp.{}", std::process::id()));
        PathBuf::from(name)
    };
    fs::write(&tmp, json.as_bytes())?;
    fs::rename(&tmp, settings).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e
    })
}

/// The four Claude hook events and the command suffix we add to each.
fn install_entries(exe: &str) -> [(&'static str, String); 4] {
    [
        ("Stop", format!("{exe} notify done # {MARKER}")),
        ("Notification", format!("{exe} notify attention # {MARKER}")),
        ("PermissionRequest", format!("{exe} notify attention # {MARKER}")),
        ("UserPromptSubmit", format!("{exe} hook working # {MARKER}")),
    ]
}

/// Pure settings.json install transform, operating on an in-memory `Value` with
/// no disk I/O (unit-testable). Mirrors the `jq` program in `hooks/install.sh`:
/// idempotent clean of our marker → optional prune of noisy built-ins → add ours.
pub fn transform_install(root: &mut Value, exe: &str, prune: bool) {
    let hooks = ensure_hooks_object(root);

    let entries = install_entries(exe);
    let events: Vec<&str> = entries.iter().map(|(e, _)| *e).collect();

    // Idempotency: drop any previously-installed entries of ours.
    for event in &events {
        clean_group(hooks, event, |cmd| cmd.contains(MARKER));
    }

    // Optional: remove plain built-in notification spam.
    if prune {
        clean_group(hooks, "Stop", |cmd| {
            cmd.contains("display notification \"Done\"") || cmd.contains("notify-send")
        });
        clean_group(hooks, "Notification", |cmd| {
            cmd.contains("display notification") || cmd.contains("notify-send")
        });
    }

    // Add ours.
    for (event, command) in &entries {
        append_entry(hooks, event, command);
    }

    drop_empty_groups(hooks);
}

/// Pure settings.json uninstall transform (unit-testable). Mirrors
/// `hooks/uninstall.sh`: strip our marked entries across every hook event and
/// drop any group that becomes empty.
pub fn transform_uninstall(root: &mut Value) {
    let Some(hooks) = root.get_mut("hooks").and_then(Value::as_object_mut) else {
        return;
    };
    let events: Vec<String> = hooks.keys().cloned().collect();
    for event in &events {
        clean_group(hooks, event, |cmd| cmd.contains(MARKER));
    }
    drop_empty_groups(hooks);
}

// --- Value helpers -----------------------------------------------------------

/// Ensure `root.hooks` is an object and return a mutable reference to it.
fn ensure_hooks_object(root: &mut Value) -> &mut serde_json::Map<String, Value> {
    if !root.is_object() {
        *root = json!({});
    }
    let obj = root.as_object_mut().expect("root is an object");
    if !obj.get("hooks").map(Value::is_object).unwrap_or(false) {
        obj.insert("hooks".to_string(), json!({}));
    }
    obj.get_mut("hooks")
        .and_then(Value::as_object_mut)
        .expect("hooks is an object")
}

/// For one hook event: within each group, drop inner hooks whose command matches
/// `pred`; mirrors the jq `clean($sub)` with `select(... | not)`. Missing group
/// is a no-op.
fn clean_group<F>(hooks: &mut serde_json::Map<String, Value>, event: &str, pred: F)
where
    F: Fn(&str) -> bool,
{
    let Some(groups) = hooks.get_mut(event).and_then(Value::as_array_mut) else {
        return;
    };
    for group in groups.iter_mut() {
        if let Some(inner) = group.get_mut("hooks").and_then(Value::as_array_mut) {
            inner.retain(|h| {
                let cmd = h.get("command").and_then(Value::as_str).unwrap_or("");
                !pred(cmd)
            });
        }
    }
}

/// Append a standard Claude hook group `{"hooks":[{"type":"command","command":..}]}`
/// under `event`, creating the group array if needed.
fn append_entry(hooks: &mut serde_json::Map<String, Value>, event: &str, command: &str) {
    let entry = json!({ "hooks": [ { "type": "command", "command": command } ] });
    match hooks.get_mut(event).and_then(Value::as_array_mut) {
        Some(arr) => arr.push(entry),
        None => {
            hooks.insert(event.to_string(), json!([entry]));
        }
    }
}

/// Drop groups with an empty inner `hooks` array, then drop any event whose group
/// array is now empty. Mirrors the jq `map(select((.hooks|length) > 0))` plus the
/// cleanup that removes empty event keys.
fn drop_empty_groups(hooks: &mut serde_json::Map<String, Value>) {
    let events: Vec<String> = hooks.keys().cloned().collect();
    for event in &events {
        if let Some(groups) = hooks.get_mut(event).and_then(Value::as_array_mut) {
            groups.retain(|g| {
                g.get("hooks")
                    .and_then(Value::as_array)
                    .map(|a| !a.is_empty())
                    .unwrap_or(false)
            });
            if groups.is_empty() {
                hooks.remove(event);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // --- reclassify ----------------------------------------------------------

    #[test]
    fn reclassify_waiting_attention_becomes_done() {
        assert_eq!(
            reclassify("attention", "Claude is waiting for your input"),
            "done"
        );
    }

    #[test]
    fn reclassify_other_messages_unchanged() {
        assert_eq!(reclassify("attention", "needs permission"), "attention");
        // The phrase on a non-attention event is left alone.
        assert_eq!(reclassify("done", "waiting for your input"), "done");
        assert_eq!(reclassify("done", "anything"), "done");
    }

    #[test]
    fn focus_flags_match_parity() {
        assert!(focus_flags_match("111"));
        assert!(focus_flags_match("119xyz"));
        assert!(!focus_flags_match("110"));
        assert!(!focus_flags_match("101"));
        assert!(!focus_flags_match("011"));
        assert!(!focus_flags_match("11"));
        assert!(!focus_flags_match(""));
    }

    // --- settings.json install transform -------------------------------------

    const EXE: &str = "/opt/agent-monitor";

    fn commands_for(root: &Value, event: &str) -> Vec<String> {
        root.get("hooks")
            .and_then(|h| h.get(event))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|g| g.get("hooks").and_then(Value::as_array))
            .flatten()
            .filter_map(|h| h.get("command").and_then(Value::as_str))
            .map(|s| s.to_string())
            .collect()
    }

    #[test]
    fn install_adds_four_events() {
        let mut v = json!({});
        transform_install(&mut v, EXE, false);
        for event in ["Stop", "Notification", "PermissionRequest", "UserPromptSubmit"] {
            let cmds = commands_for(&v, event);
            assert_eq!(cmds.len(), 1, "{event} should have exactly one entry");
            assert!(cmds[0].contains(MARKER));
        }
        assert!(commands_for(&v, "Stop")[0].contains("notify done"));
        assert!(commands_for(&v, "Notification")[0].contains("notify attention"));
        assert!(commands_for(&v, "PermissionRequest")[0].contains("notify attention"));
        assert!(commands_for(&v, "UserPromptSubmit")[0].contains("hook working"));
    }

    #[test]
    fn install_is_idempotent() {
        let mut v = json!({});
        transform_install(&mut v, EXE, false);
        transform_install(&mut v, EXE, false);
        for event in ["Stop", "Notification", "PermissionRequest", "UserPromptSubmit"] {
            assert_eq!(
                commands_for(&v, event).len(),
                1,
                "{event} should still have exactly one entry after a second install"
            );
        }
    }

    #[test]
    fn install_preserves_unrelated_hook() {
        let mut v = json!({
            "hooks": {
                "Stop": [
                    { "hooks": [ { "type": "command", "command": "my-own-thing" } ] }
                ]
            },
            "otherKey": "keepme"
        });
        transform_install(&mut v, EXE, false);

        let stop = commands_for(&v, "Stop");
        assert!(stop.iter().any(|c| c == "my-own-thing"), "user hook survives");
        assert!(stop.iter().any(|c| c.contains(MARKER)), "ours added");
        assert_eq!(stop.len(), 2);
        assert_eq!(v.get("otherKey").and_then(Value::as_str), Some("keepme"));
    }

    #[test]
    fn prune_noisy_removes_plain_notifier_lines() {
        let mut v = json!({
            "hooks": {
                "Stop": [
                    { "hooks": [ { "type": "command", "command": "osascript -e 'display notification \"Done\"'" } ] },
                    { "hooks": [ { "type": "command", "command": "notify-send Stop done" } ] },
                    { "hooks": [ { "type": "command", "command": "keep-me" } ] }
                ],
                "Notification": [
                    { "hooks": [ { "type": "command", "command": "osascript -e 'display notification \"x\"'" } ] }
                ]
            }
        });
        transform_install(&mut v, EXE, true);

        let stop = commands_for(&v, "Stop");
        assert!(!stop.iter().any(|c| c.contains("display notification \"Done\"")));
        assert!(!stop.iter().any(|c| c.contains("notify-send")));
        assert!(stop.iter().any(|c| c == "keep-me"), "non-noisy user hook kept");
        assert!(stop.iter().any(|c| c.contains(MARKER)), "ours added");

        let notif = commands_for(&v, "Notification");
        assert!(!notif.iter().any(|c| c.contains("display notification") && !c.contains(MARKER)));
        assert!(notif.iter().any(|c| c.contains(MARKER)));
    }

    // --- settings.json uninstall transform -----------------------------------

    #[test]
    fn uninstall_removes_only_marked_and_drops_empty_groups() {
        let mut v = json!({});
        transform_install(&mut v, EXE, false);
        // Add an unrelated user hook that must survive.
        v["hooks"]["Stop"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "hooks": [ { "type": "command", "command": "user-stop" } ] }));

        transform_uninstall(&mut v);

        // Only the user's Stop entry remains; the other events are dropped empty.
        let stop = commands_for(&v, "Stop");
        assert_eq!(stop, vec!["user-stop".to_string()]);
        let hooks = v.get("hooks").and_then(Value::as_object).unwrap();
        assert!(!hooks.contains_key("Notification"), "empty group dropped");
        assert!(!hooks.contains_key("PermissionRequest"), "empty group dropped");
        assert!(!hooks.contains_key("UserPromptSubmit"), "empty group dropped");
    }

    #[test]
    fn uninstall_no_hooks_is_noop() {
        let mut v = json!({ "otherKey": 1 });
        transform_uninstall(&mut v);
        assert_eq!(v, json!({ "otherKey": 1 }));
    }
}
