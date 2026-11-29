//! Per-pane state, stored as one JSON file per pane. No daemon, lock-free: each
//! hook writes only its own pane's file. Parity with the `cm_state_*` helpers in
//! `scripts/lib.sh` and the key stamps in `scripts/state.sh`, with the on-disk
//! format switched from `key=value` lines to JSON.

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::config;

/// Per-pane state. Fields map to the old `key=value` keys: `state`, `unseen`,
/// `ts`, `last_notify_state`, `last_notify_ts`.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PaneState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default)]
    pub unseen: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ts: Option<i64>,
    /// Kept for forward-compat; not read or written by any current code path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_notify_state: Option<String>,
    /// Kept for forward-compat; not read or written by any current code path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_notify_ts: Option<i64>,
    /// The attention/permission text from the last attention stamp. Persisted so
    /// the sidebar notifier can show it; cleared when a turn starts or finishes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Unix seconds. Mirrors `cm_now`.
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Whether an attention timestamp is still within the TTL. Mirrors `cm_fresh`.
/// A missing ts is handled by the caller as not-fresh.
pub fn fresh(ts: i64) -> bool {
    now() - ts < config::attention_ttl()
}

/// The state directory: `CM_STATE_DIR` override, else
/// `${XDG_STATE_HOME:-$HOME/.local/state}/tmux-agent-monitor`.
/// Created best-effort on use.
pub fn state_dir() -> PathBuf {
    let dir = if let Ok(d) = std::env::var(config::ENV_STATE_DIR) {
        PathBuf::from(d)
    } else {
        let base = std::env::var("XDG_STATE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                let home = std::env::var("HOME").unwrap_or_default();
                PathBuf::from(home).join(".local/state")
            });
        base.join("tmux-agent-monitor")
    };
    let _ = fs::create_dir_all(&dir);
    dir
}

/// Strip a leading `%` from a pane id (bash `${1#%}`).
fn pane_num(pane_id: &str) -> &str {
    pane_id.strip_prefix('%').unwrap_or(pane_id)
}

/// Path to a pane's state file: `<dir>/pane-<id>.json`. Mirrors `cm_state_file`.
pub fn state_file(pane_id: &str) -> PathBuf {
    state_dir().join(format!("pane-{}.json", pane_num(pane_id)))
}

/// Load a pane's state. Missing or invalid file → default `PaneState`.
pub fn load(pane_id: &str) -> PaneState {
    let path = state_file(pane_id);
    match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(_) => PaneState::default(),
    }
}

/// Save a pane's state atomically: write a temp file in the same dir, then
/// rename over the target. Mirrors the temp-then-mv pattern in `cm_state_set`.
pub fn save(pane_id: &str, st: &PaneState) {
    let path = state_file(pane_id);
    let tmp = path.with_extension(format!("json.{}", std::process::id()));
    let Ok(json) = serde_json::to_vec(st) else {
        return;
    };
    if fs::write(&tmp, &json).is_ok() {
        if fs::rename(&tmp, &path).is_err() {
            let _ = fs::remove_file(&tmp);
        }
    } else {
        let _ = fs::remove_file(&tmp);
    }
}

// --- setter helpers (load-modify-save), mirroring the hook stamps ------------

/// From the UserPromptSubmit hook: state=working, unseen=0, ts=now.
pub fn set_working(pane_id: &str) {
    let mut st = load(pane_id);
    st.state = Some("working".to_string());
    st.unseen = 0;
    st.ts = Some(now());
    st.message = None;
    save(pane_id, &st);
}

/// From the tmux pane-focus-in hook: clear the unseen badge.
pub fn set_seen(pane_id: &str) {
    let mut st = load(pane_id);
    st.unseen = 0;
    save(pane_id, &st);
}

/// state=attention, unseen=1, ts=now, plus the optional permission message.
pub fn set_attention(pane_id: &str, message: Option<&str>) {
    let mut st = load(pane_id);
    st.state = Some("attention".to_string());
    st.unseen = 1;
    st.ts = Some(now());
    st.message = message.map(str::to_string);
    save(pane_id, &st);
}

/// state=idle, unseen=1, ts=now (folds to "done" when displayed unseen).
pub fn set_done(pane_id: &str) {
    let mut st = load(pane_id);
    st.state = Some("idle".to_string());
    st.unseen = 1;
    st.ts = Some(now());
    st.message = None;
    save(pane_id, &st);
}

/// Path to a pane's subagent append-log: `<dir>/pane-<id>.subagents`.
pub fn subagents_file(pane_id: &str) -> PathBuf {
    state_dir().join(format!("pane-{}.subagents", pane_num(pane_id)))
}

/// Replace every `\r`, `\n`, `\t` with a space, then trim. Guarantees one event
/// is exactly one line and the tab split stays unambiguous.
fn sanitize_field(s: &str) -> String {
    s.replace(['\r', '\n', '\t'], " ").trim().to_string()
}

/// Append a line to a pane's subagent log. Best-effort: no-op on any I/O error.
fn append_subagent_line(pane_id: &str, line: &str) {
    let path = subagents_file(pane_id);
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(line.as_bytes());
    }
}

/// Record a subagent spawn (a `start` line). Best-effort, no-op on any error.
pub fn append_subagent(pane_id: &str, id: &str, kind: &str, desc: &str) {
    let line = format!(
        "start\t{}\t{}\t{}\n",
        sanitize_field(id),
        sanitize_field(kind),
        sanitize_field(desc),
    );
    append_subagent_line(pane_id, &line);
}

/// Record a subagent completion (a `done` line). Best-effort, no-op on any error.
pub fn complete_subagent(pane_id: &str, id: &str) {
    let line = format!("done\t{}\n", sanitize_field(id));
    append_subagent_line(pane_id, &line);
}

/// Load the currently-running subagents: starts minus matching dones, in spawn
/// (file) order. Returns `(kind, desc)` pairs. Missing/unreadable file → empty.
pub fn load_subagents(pane_id: &str) -> Vec<(String, String)> {
    let Ok(text) = fs::read_to_string(subagents_file(pane_id)) else {
        return Vec::new();
    };

    let mut starts: Vec<(String, String, String)> = Vec::new();
    let mut done: std::collections::HashSet<String> = std::collections::HashSet::new();
    for line in text.lines() {
        if line.is_empty() {
            continue;
        }
        let mut fields = line.splitn(4, '\t');
        match fields.next() {
            Some("start") => {
                let id = fields.next().unwrap_or("").to_string();
                let kind = fields.next().unwrap_or("").to_string();
                let desc = fields.next().unwrap_or("").to_string();
                starts.push((id, kind, desc));
            }
            Some("done") => {
                if let Some(id) = fields.next() {
                    done.insert(id.to_string());
                }
            }
            _ => {}
        }
    }

    starts
        .into_iter()
        .filter(|(id, _, _)| !done.contains(id))
        .map(|(_, kind, desc)| (kind, desc))
        .collect()
}

/// Remove a pane's subagent log. Best-effort.
pub fn clear_subagents(pane_id: &str) {
    let _ = fs::remove_file(subagents_file(pane_id));
}

/// Delete every `pane-*.json` and `pane-*.subagents` whose id is not in
/// `live_ids`. Mirrors `cm_state_gc`. `live_ids` may contain ids with or without
/// a leading `%`.
pub fn gc(live_ids: &[String]) {
    let live: Vec<&str> = live_ids.iter().map(|s| pane_num(s)).collect();
    let dir = state_dir();
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(id) = name.strip_prefix("pane-").and_then(|s| {
            s.strip_suffix(".json").or_else(|| s.strip_suffix(".subagents"))
        }) else {
            continue;
        };
        if !live.contains(&id) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    // Tests mutate the process-wide CM_STATE_DIR env var. Rust runs tests in
    // parallel threads sharing one env, so serialize every test that touches
    // the state dir behind this lock.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    /// A unique temp dir for a test, set as CM_STATE_DIR. Returns the guard so
    /// the env stays stable for the lock's lifetime.
    fn with_temp_dir<'a>() -> (std::sync::MutexGuard<'a, ()>, PathBuf) {
        let guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let unique = format!(
            "am-test-{}-{}",
            std::process::id(),
            now_nanos(),
        );
        let dir = std::env::temp_dir().join(unique);
        fs::create_dir_all(&dir).unwrap();
        std::env::set_var(config::ENV_STATE_DIR, &dir);
        (guard, dir)
    }

    fn now_nanos() -> u128 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    }

    #[test]
    fn pane_state_json_round_trip() {
        let st = PaneState {
            state: Some("working".to_string()),
            unseen: 1,
            ts: Some(1234567890),
            last_notify_state: None,
            last_notify_ts: None,
            message: Some("needs permission".to_string()),
        };
        let json = serde_json::to_vec(&st).unwrap();
        let back: PaneState = serde_json::from_slice(&json).unwrap();
        assert_eq!(st, back);
    }

    #[test]
    fn message_none_omitted_from_json() {
        let st = PaneState::default();
        let json = String::from_utf8(serde_json::to_vec(&st).unwrap()).unwrap();
        assert!(!json.contains("message"));
    }

    #[test]
    fn default_pane_state_round_trip() {
        let st = PaneState::default();
        let json = serde_json::to_vec(&st).unwrap();
        let back: PaneState = serde_json::from_slice(&json).unwrap();
        assert_eq!(st, back);
        assert_eq!(st.unseen, 0);
    }

    #[test]
    fn save_then_load_returns_saved_value() {
        let (_guard, dir) = with_temp_dir();
        let st = PaneState {
            state: Some("attention".to_string()),
            unseen: 1,
            ts: Some(42),
            last_notify_state: None,
            last_notify_ts: None,
            message: None,
        };
        save("%7", &st);
        // '%' is stripped in the file name.
        assert!(dir.join("pane-7.json").exists());
        let loaded = load("%7");
        assert_eq!(loaded, st);
    }

    #[test]
    fn load_missing_is_default() {
        let (_guard, _dir) = with_temp_dir();
        assert_eq!(load("%999"), PaneState::default());
    }

    #[test]
    fn fresh_within_ttl_true_past_ttl_false() {
        let ttl = config::attention_ttl();
        let now = now();
        // Just under TTL → fresh.
        assert!(fresh(now - (ttl - 2)));
        // Past TTL → not fresh.
        assert!(!fresh(now - (ttl + 10)));
    }

    #[test]
    fn gc_deletes_absent_keeps_present() {
        let (_guard, dir) = with_temp_dir();
        save("%1", &PaneState::default());
        save("%2", &PaneState::default());
        assert!(dir.join("pane-1.json").exists());
        assert!(dir.join("pane-2.json").exists());

        gc(&["%1".to_string()]);

        assert!(dir.join("pane-1.json").exists(), "live id kept");
        assert!(!dir.join("pane-2.json").exists(), "absent id deleted");
    }

    #[test]
    fn setters_stamp_expected_fields() {
        let (_guard, _dir) = with_temp_dir();
        set_working("%3");
        let w = load("%3");
        assert_eq!(w.state.as_deref(), Some("working"));
        assert_eq!(w.unseen, 0);
        assert!(w.ts.is_some());

        set_attention("%3", None);
        let a = load("%3");
        assert_eq!(a.state.as_deref(), Some("attention"));
        assert_eq!(a.unseen, 1);

        set_seen("%3");
        assert_eq!(load("%3").unseen, 0);

        set_done("%3");
        let d = load("%3");
        assert_eq!(d.state.as_deref(), Some("idle"));
        assert_eq!(d.unseen, 1);
    }

    #[test]
    fn subagent_start_then_load_round_trip() {
        let (_guard, _dir) = with_temp_dir();
        append_subagent("%1", "t1", "code-reviewer", "review auth");
        assert_eq!(
            load_subagents("%1"),
            vec![("code-reviewer".to_string(), "review auth".to_string())]
        );
    }

    #[test]
    fn subagent_start_then_matching_done_loads_empty() {
        let (_guard, _dir) = with_temp_dir();
        append_subagent("%1", "t1", "code-reviewer", "review auth");
        complete_subagent("%1", "t1");
        assert!(load_subagents("%1").is_empty());
    }

    #[test]
    fn subagent_done_for_other_id_leaves_start_visible() {
        let (_guard, _dir) = with_temp_dir();
        append_subagent("%1", "t1", "code-reviewer", "review auth");
        complete_subagent("%1", "t2");
        assert_eq!(
            load_subagents("%1"),
            vec![("code-reviewer".to_string(), "review auth".to_string())]
        );
    }

    #[test]
    fn subagent_two_starts_accumulate_in_order() {
        let (_guard, _dir) = with_temp_dir();
        append_subagent("%1", "t1", "code-reviewer", "review auth");
        append_subagent("%1", "t2", "tester", "write tests");
        assert_eq!(
            load_subagents("%1"),
            vec![
                ("code-reviewer".to_string(), "review auth".to_string()),
                ("tester".to_string(), "write tests".to_string()),
            ]
        );
    }

    #[test]
    fn subagent_sanitize_collapses_control_chars_to_one_line() {
        let (_guard, _dir) = with_temp_dir();
        append_subagent("%1", "t1", "multi\nline\tkind", "a\ndesc\twith\rchars");
        let text = fs::read_to_string(subagents_file("%1")).unwrap();
        assert_eq!(text.lines().count(), 1, "exactly one start line");
        assert_eq!(
            load_subagents("%1"),
            vec![(
                "multi line kind".to_string(),
                "a desc with chars".to_string()
            )]
        );
    }

    #[test]
    fn subagent_empty_desc_loads_as_empty_string() {
        let (_guard, _dir) = with_temp_dir();
        append_subagent("%1", "t1", "code-reviewer", "");
        assert_eq!(
            load_subagents("%1"),
            vec![("code-reviewer".to_string(), String::new())]
        );
    }

    #[test]
    fn clear_subagents_removes_file() {
        let (_guard, _dir) = with_temp_dir();
        append_subagent("%1", "t1", "code-reviewer", "review auth");
        clear_subagents("%1");
        assert!(load_subagents("%1").is_empty());
        assert!(!subagents_file("%1").exists());
    }

    #[test]
    fn load_subagents_missing_file_is_empty() {
        let (_guard, _dir) = with_temp_dir();
        assert!(load_subagents("%999").is_empty());
    }

    #[test]
    fn gc_deletes_dead_subagents_keeps_live() {
        let (_guard, dir) = with_temp_dir();
        append_subagent("%1", "t1", "code-reviewer", "review auth");
        append_subagent("%2", "t2", "tester", "write tests");
        assert!(dir.join("pane-1.subagents").exists());
        assert!(dir.join("pane-2.subagents").exists());

        gc(&["%1".to_string()]);

        assert!(dir.join("pane-1.subagents").exists(), "live id kept");
        assert!(!dir.join("pane-2.subagents").exists(), "dead id deleted");
    }

    #[test]
    fn attention_message_persists_and_clears() {
        let (_guard, _dir) = with_temp_dir();
        set_attention("%5", Some("needs permission"));
        assert_eq!(load("%5").message.as_deref(), Some("needs permission"));

        // set_seen must not touch the message.
        set_seen("%5");
        assert_eq!(load("%5").message.as_deref(), Some("needs permission"));

        // A new turn clears it.
        set_working("%5");
        assert_eq!(load("%5").message, None);

        // A finished turn also clears it.
        set_attention("%5", Some("needs permission"));
        set_done("%5");
        assert_eq!(load("%5").message, None);
    }
}
