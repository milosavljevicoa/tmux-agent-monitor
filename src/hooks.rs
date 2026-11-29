//! Write/integration path: short-lived subcommands invoked by Claude Code hooks
//! and the tmux pane-focus-in hook, plus the `settings.json` installers.
//!
//! Parity with the bash scripts `scripts/state.sh`, `scripts/notify.sh`,
//! `cm_install_focus_hook` in `scripts/lib.sh`, and
//! `hooks/install.sh` / `hooks/uninstall.sh`. Desktop dispatch no longer lives
//! here — the `notify` hook only reclassifies and stamps pane state; the
//! always-on sidebar owns all notification dispatch.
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
    state::clear_subagents(&pane);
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
/// the reclassify rule, and stamps authoritative pane state. It does not fire a
/// desktop notification; the sidebar is the notifier.
pub fn notify(event: &str) {
    let Some(pane) = tmux_pane() else { return };
    let message = read_stdin_message();
    let event = reclassify(event, &message);

    match event {
        "attention" => state::set_attention(&pane, (!message.is_empty()).then_some(message.as_str())),
        "done" => state::set_done(&pane),
        _ => return,
    }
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

// --- subagent tracking (PreToolUse/PostToolUse on the Task tool) -------------

/// `hook subagent` — from the PreToolUse/Task hook. Records a spawned subagent
/// under the top-level pane (`$TMUX_PANE`). No-op when the pane is empty, the
/// tool is not `Task`, or the Task is backgrounded. Non-fatal.
pub fn run_subagent() {
    let Some(pane) = tmux_pane() else { return };
    let mut buf = String::new();
    if std::io::stdin().read_to_string(&mut buf).is_err() {
        return;
    }
    let Some((id, kind, desc)) = extract_subagent_spawn(&buf) else {
        return;
    };
    state::append_subagent(&pane, &id, &kind, &desc);
}

/// `hook subagent-done` — from the PostToolUse/Task hook. Records a subagent
/// completion so the matching entry stops showing. No-op when the pane is empty,
/// the tool is not `Task`, or there is no `tool_use_id` to correlate. Non-fatal.
pub fn run_subagent_done() {
    let Some(pane) = tmux_pane() else { return };
    let mut buf = String::new();
    if std::io::stdin().read_to_string(&mut buf).is_err() {
        return;
    }
    let Some(id) = extract_subagent_done(&buf) else {
        return;
    };
    state::complete_subagent(&pane, &id);
}

/// Parse a PreToolUse/Task hook JSON into `(id, kind, desc)`. Returns `None`
/// when the JSON is unparseable, `tool_name` is not `Task`, or the Task is
/// backgrounded (hidden). A missing `tool_use_id` falls back to `""`;
/// `subagent_type` falls back to `"subagent"`; `description` falls back to `""`.
fn extract_subagent_spawn(json: &str) -> Option<(String, String, String)> {
    let v: Value = serde_json::from_str(json).ok()?;
    if v.get("tool_name").and_then(Value::as_str) != Some("Task") {
        return None;
    }
    let input = v.get("tool_input");
    let backgrounded = input
        .and_then(|i| i.get("run_in_background"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if backgrounded {
        return None;
    }
    let id = v
        .get("tool_use_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let kind = input
        .and_then(|i| i.get("subagent_type"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("subagent")
        .to_string();
    let desc = input
        .and_then(|i| i.get("description"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Some((id, kind, desc))
}

/// Parse a PostToolUse/Task hook JSON into the `tool_use_id` to complete.
/// Returns `None` when unparseable, `tool_name` is not `Task`, or the
/// `tool_use_id` is missing/empty (nothing to correlate).
fn extract_subagent_done(json: &str) -> Option<String> {
    let v: Value = serde_json::from_str(json).ok()?;
    if v.get("tool_name").and_then(Value::as_str) != Some("Task") {
        return None;
    }
    v.get("tool_use_id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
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

/// The Claude hook events, an optional tool-name matcher, and the command we add
/// to each. The four state hooks carry no matcher; the two subagent hooks match
/// the `Task` tool.
fn install_entries(exe: &str) -> [(&'static str, Option<&'static str>, String); 6] {
    [
        ("Stop", None, format!("{exe} notify done # {MARKER}")),
        ("Notification", None, format!("{exe} notify attention # {MARKER}")),
        ("PermissionRequest", None, format!("{exe} notify attention # {MARKER}")),
        ("UserPromptSubmit", None, format!("{exe} hook working # {MARKER}")),
        ("PreToolUse", Some("Task"), format!("{exe} hook subagent # {MARKER}")),
        ("PostToolUse", Some("Task"), format!("{exe} hook subagent-done # {MARKER}")),
    ]
}

/// Pure settings.json install transform, operating on an in-memory `Value` with
/// no disk I/O (unit-testable). Mirrors the `jq` program in `hooks/install.sh`:
/// idempotent clean of our marker → optional prune of noisy built-ins → add ours.
pub fn transform_install(root: &mut Value, exe: &str, prune: bool) {
    let hooks = ensure_hooks_object(root);

    let entries = install_entries(exe);
    let events: Vec<&str> = entries.iter().map(|(e, _, _)| *e).collect();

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
    for (event, matcher, command) in &entries {
        append_entry(hooks, event, *matcher, command);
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
/// under `event`, creating the group array if needed. With `Some(matcher)`, the
/// group carries a `"matcher"` field; with `None`, it has none.
fn append_entry(
    hooks: &mut serde_json::Map<String, Value>,
    event: &str,
    matcher: Option<&str>,
    command: &str,
) {
    let entry = match matcher {
        Some(m) => json!({ "matcher": m, "hooks": [ { "type": "command", "command": command } ] }),
        None => json!({ "hooks": [ { "type": "command", "command": command } ] }),
    };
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

    /// The matcher on the (single) group under `event`, if any.
    fn matcher_for(root: &Value, event: &str) -> Option<String> {
        root.get("hooks")
            .and_then(|h| h.get(event))
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(|g| g.get("matcher"))
            .and_then(Value::as_str)
            .map(|s| s.to_string())
    }

    const ALL_EVENTS: [&str; 6] = [
        "Stop",
        "Notification",
        "PermissionRequest",
        "UserPromptSubmit",
        "PreToolUse",
        "PostToolUse",
    ];

    #[test]
    fn install_adds_six_events() {
        let mut v = json!({});
        transform_install(&mut v, EXE, false);
        for event in ALL_EVENTS {
            let cmds = commands_for(&v, event);
            assert_eq!(cmds.len(), 1, "{event} should have exactly one entry");
            assert!(cmds[0].contains(MARKER));
        }
        assert!(commands_for(&v, "Stop")[0].contains("notify done"));
        assert!(commands_for(&v, "Notification")[0].contains("notify attention"));
        assert!(commands_for(&v, "PermissionRequest")[0].contains("notify attention"));
        assert!(commands_for(&v, "UserPromptSubmit")[0].contains("hook working"));
        assert!(commands_for(&v, "PreToolUse")[0].contains("hook subagent"));
        assert!(commands_for(&v, "PostToolUse")[0].contains("hook subagent-done"));

        // The four state hooks carry no matcher; the two Task hooks do.
        for event in ["Stop", "Notification", "PermissionRequest", "UserPromptSubmit"] {
            assert_eq!(matcher_for(&v, event), None, "{event} has no matcher");
        }
        assert_eq!(matcher_for(&v, "PreToolUse").as_deref(), Some("Task"));
        assert_eq!(matcher_for(&v, "PostToolUse").as_deref(), Some("Task"));
    }

    #[test]
    fn install_is_idempotent() {
        let mut v = json!({});
        transform_install(&mut v, EXE, false);
        transform_install(&mut v, EXE, false);
        for event in ALL_EVENTS {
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
        assert!(!hooks.contains_key("PreToolUse"), "empty group dropped");
        assert!(!hooks.contains_key("PostToolUse"), "empty group dropped");
    }

    #[test]
    fn uninstall_no_hooks_is_noop() {
        let mut v = json!({ "otherKey": 1 });
        transform_uninstall(&mut v);
        assert_eq!(v, json!({ "otherKey": 1 }));
    }

    // --- subagent spawn/done extraction --------------------------------------

    #[test]
    fn spawn_extracts_id_kind_desc() {
        let json = r#"{
            "tool_name": "Task",
            "tool_use_id": "toolu_123",
            "tool_input": {
                "subagent_type": "code-reviewer",
                "description": "review auth",
                "prompt": "do it"
            }
        }"#;
        assert_eq!(
            extract_subagent_spawn(json),
            Some((
                "toolu_123".to_string(),
                "code-reviewer".to_string(),
                "review auth".to_string()
            ))
        );
    }

    #[test]
    fn spawn_background_task_is_noop() {
        let json = r#"{
            "tool_name": "Task",
            "tool_use_id": "toolu_123",
            "tool_input": {
                "subagent_type": "code-reviewer",
                "description": "review auth",
                "run_in_background": true
            }
        }"#;
        assert_eq!(extract_subagent_spawn(json), None);
    }

    #[test]
    fn spawn_non_task_tool_is_noop() {
        let json = r#"{ "tool_name": "Bash", "tool_use_id": "toolu_1", "tool_input": {} }"#;
        assert_eq!(extract_subagent_spawn(json), None);
    }

    #[test]
    fn spawn_missing_subagent_type_falls_back() {
        let json = r#"{
            "tool_name": "Task",
            "tool_use_id": "toolu_1",
            "tool_input": { "description": "whatever" }
        }"#;
        assert_eq!(
            extract_subagent_spawn(json),
            Some(("toolu_1".to_string(), "subagent".to_string(), "whatever".to_string()))
        );
    }

    #[test]
    fn spawn_empty_subagent_type_and_missing_desc_fall_back() {
        let json = r#"{
            "tool_name": "Task",
            "tool_use_id": "toolu_1",
            "tool_input": { "subagent_type": "" }
        }"#;
        assert_eq!(
            extract_subagent_spawn(json),
            Some(("toolu_1".to_string(), "subagent".to_string(), String::new()))
        );
    }

    #[test]
    fn spawn_missing_tool_use_id_falls_back_to_empty() {
        let json = r#"{
            "tool_name": "Task",
            "tool_input": { "subagent_type": "tester", "description": "d" }
        }"#;
        assert_eq!(
            extract_subagent_spawn(json),
            Some((String::new(), "tester".to_string(), "d".to_string()))
        );
    }

    #[test]
    fn spawn_unparseable_is_noop() {
        assert_eq!(extract_subagent_spawn("not json"), None);
        assert_eq!(extract_subagent_spawn(""), None);
    }

    #[test]
    fn done_extracts_tool_use_id() {
        let json = r#"{ "tool_name": "Task", "tool_use_id": "toolu_123" }"#;
        assert_eq!(extract_subagent_done(json), Some("toolu_123".to_string()));
    }

    #[test]
    fn done_non_task_tool_is_noop() {
        let json = r#"{ "tool_name": "Bash", "tool_use_id": "toolu_1" }"#;
        assert_eq!(extract_subagent_done(json), None);
    }

    #[test]
    fn done_missing_or_empty_id_is_noop() {
        assert_eq!(extract_subagent_done(r#"{ "tool_name": "Task" }"#), None);
        assert_eq!(
            extract_subagent_done(r#"{ "tool_name": "Task", "tool_use_id": "" }"#),
            None
        );
    }

    #[test]
    fn spawn_then_matching_done_leaves_nothing_running() {
        let spawn = r#"{
            "tool_name": "Task",
            "tool_use_id": "toolu_x",
            "tool_input": { "subagent_type": "tester", "description": "d" }
        }"#;
        let done = r#"{ "tool_name": "Task", "tool_use_id": "toolu_x" }"#;
        let (id, _, _) = extract_subagent_spawn(spawn).unwrap();
        assert_eq!(extract_subagent_done(done), Some(id));
    }
}
