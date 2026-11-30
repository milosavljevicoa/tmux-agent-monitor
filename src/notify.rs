//! The always-on desktop notifier, owned by the sidebar TUI. Each tick it diffs
//! every pane's effective status against an in-memory snapshot, fires an
//! attention alert immediately (one per pane) and coalesces "done" alerts into a
//! single summary per window. Focus-suppressed and gated on
//! `@agent_monitor_notify`. Also owns the desktop-dispatch backends.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use crate::collect::Row;
use crate::state;
use crate::status::effective_status;
use crate::tmux;

/// One pane that just finished a turn, captured for the coalesced summary.
struct DoneEvent {
    #[allow(dead_code)]
    pane_id: String,
    agent: String,
    /// `"session:window_name"`.
    loc: String,
}

/// Panes newly entering `attention` / `done` since the last snapshot.
struct Transitions {
    attention: Vec<String>,
    done: Vec<String>,
}

pub struct Notifier {
    /// pane_id → last effective status seen.
    snapshot: HashMap<String, String>,
    pending: Vec<DoneEvent>,
    window_since: Option<Instant>,
    window: Duration,
}

impl Notifier {
    pub fn new(window: Duration) -> Notifier {
        Notifier {
            snapshot: HashMap::new(),
            pending: Vec::new(),
            window_since: None,
            window,
        }
    }

    /// Snapshot current status for every pane without firing anything. Called
    /// once at startup so pre-existing attention/done panes don't flood.
    pub fn seed(&mut self, rows: &[Row]) {
        for row in rows {
            self.snapshot
                .insert(row.pane_id.clone(), effective_status(&row.status, row.unseen).to_string());
        }
    }

    /// Diff against the snapshot, dispatch attention immediately, coalesce done.
    pub fn on_tick(&mut self, rows: &[Row], now: Instant) {
        let enabled = tmux::show_option("@agent_monitor_notify", "on") == "on";
        let t = diff(&mut self.snapshot, rows);

        if !enabled {
            self.pending.clear();
            self.window_since = None;
            return;
        }

        // Focus suppression only applies when the sidebar itself is inside a
        // tmux session ($TMUX is set). Outside tmux the user is in a separate
        // terminal and cannot see the agent pane directly, so we always notify.
        let suppress_focused = sidebar_in_tmux();

        for pane_id in &t.attention {
            if suppress_focused && is_focused(pane_id) {
                continue;
            }
            let loc = tmux::display_message(pane_id, "#{session_name}:#{window_name}")
                .unwrap_or_default();
            let agent = agent_label(rows, pane_id);
            let message = state::load(pane_id).message.unwrap_or_default();
            dispatch(&format!("⚠ {agent} needs you"), &attention_body(&loc, &message));
        }

        for pane_id in &t.done {
            if suppress_focused && is_focused(pane_id) {
                continue;
            }
            let loc = tmux::display_message(pane_id, "#{session_name}:#{window_name}")
                .unwrap_or_default();
            let agent = agent_label(rows, pane_id);
            self.pending.push(DoneEvent {
                pane_id: pane_id.clone(),
                agent,
                loc,
            });
            if self.window_since.is_none() {
                self.window_since = Some(now);
            }
        }

        if let Some(since) = self.window_since {
            if now.duration_since(since) >= self.window {
                let (title, body) = done_summary(&self.pending, 60);
                dispatch(&title, &body);
                self.pending.clear();
                self.window_since = None;
            }
        }
    }
}

/// A pane's agent name as resolved by collect, falling back to `"Agent"`.
fn agent_label(rows: &[Row], pane_id: &str) -> String {
    rows.iter()
        .find(|r| r.pane_id == pane_id && !r.agent.is_empty())
        .map(|r| r.agent.clone())
        .unwrap_or_else(|| "Agent".to_string())
}

/// Update `snapshot` for every current row, report panes newly entering
/// `attention` or `done`, and drop panes absent from `rows`.
fn diff(snapshot: &mut HashMap<String, String>, rows: &[Row]) -> Transitions {
    let mut t = Transitions {
        attention: Vec::new(),
        done: Vec::new(),
    };
    for row in rows {
        let eff = effective_status(&row.status, row.unseen);
        if snapshot.get(&row.pane_id).map(String::as_str) != Some(eff) {
            match eff {
                "attention" => t.attention.push(row.pane_id.clone()),
                "done" => t.done.push(row.pane_id.clone()),
                _ => {}
            }
        }
        snapshot.insert(row.pane_id.clone(), eff.to_string());
    }
    let present: std::collections::HashSet<&str> = rows.iter().map(|r| r.pane_id.as_str()).collect();
    snapshot.retain(|pane_id, _| present.contains(pane_id.as_str()));
    t
}

/// The attention notification body: the location, plus ` — <message>` when set.
fn attention_body(loc: &str, message: &str) -> String {
    if message.is_empty() {
        loc.to_string()
    } else {
        format!("{loc} — {message}")
    }
}

/// Build the coalesced "done" summary title + body, keeping the body within
/// `width` columns. A single event names the agent; many events report a count
/// plus as many whole locations as fit, with a ` +<k> more` marker for the rest.
fn done_summary(events: &[DoneEvent], width: usize) -> (String, String) {
    if events.len() == 1 {
        return (format!("✓ {} done", events[0].agent), events[0].loc.clone());
    }

    let title = format!("✓ {} agents done", events.len());
    let locs: Vec<&str> = events.iter().map(|e| e.loc.as_str()).collect();
    (title, fit_locations(&locs, width))
}

/// Join as many whole locations as fit within `width`, appending ` +<k> more`
/// for the omitted ones. If not even the first location plus its marker fits,
/// the body is just `"+<n> more"`.
fn fit_locations(locs: &[&str], width: usize) -> String {
    let total = locs.len();
    let mut shown = 0;
    let mut body = String::new();

    for (i, loc) in locs.iter().enumerate() {
        let mut candidate = body.clone();
        if i > 0 {
            candidate.push_str(", ");
        }
        candidate.push_str(loc);

        let omitted = total - (i + 1);
        let marker = if omitted > 0 {
            format!(" +{omitted} more")
        } else {
            String::new()
        };

        if candidate.chars().count() + marker.chars().count() <= width {
            body = candidate;
            shown = i + 1;
        } else {
            break;
        }
    }

    let omitted = total - shown;
    if shown == 0 {
        return format!("+{total} more");
    }
    if omitted > 0 {
        body.push_str(&format!(" +{omitted} more"));
    }
    body
}

/// True when the sidebar process itself lives inside a tmux session (`$TMUX` is
/// set and non-empty). Used to decide whether focus suppression applies.
fn sidebar_in_tmux() -> bool {
    std::env::var("TMUX").map(|v| !v.is_empty()).unwrap_or(false)
}

/// The pane is focused when it is the active pane of the active window of an
/// attached session (flags match `11[1-9]*`). A failed/empty display-message is
/// treated as not-focused (non-fatal).
fn is_focused(pane: &str) -> bool {
    let flags = match tmux::display_message(pane, "#{pane_active}#{window_active}#{session_attached}")
    {
        Some(f) => f,
        None => return false,
    };
    focus_flags_match(&flags)
}

/// Match `11[1-9]*`: active pane, active window, and at least one attached
/// session.
fn focus_flags_match(flags: &str) -> bool {
    let bytes = flags.as_bytes();
    bytes.len() >= 3 && bytes[0] == b'1' && bytes[1] == b'1' && matches!(bytes[2], b'1'..=b'9')
}

/// Fire exactly one desktop notification via the first available backend.
/// Minimal: plain title + message, no click-to-jump.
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

#[cfg(test)]
mod tests {
    use super::*;

    fn row(pane_id: &str, status: &str, unseen: u8) -> Row {
        Row {
            pane_id: pane_id.to_string(),
            session: "s".to_string(),
            win_index: "0".to_string(),
            win_name: "w".to_string(),
            status: status.to_string(),
            unseen,
            agent: "claude".to_string(),
            display_title: String::new(),
            subagents: Vec::new(),
        }
    }

    fn event(loc: &str) -> DoneEvent {
        DoneEvent {
            pane_id: "%0".to_string(),
            agent: "claude".to_string(),
            loc: loc.to_string(),
        }
    }

    #[test]
    fn diff_reports_new_attention() {
        let mut snap = HashMap::new();
        let t = diff(&mut snap, &[row("%1", "attention", 1)]);
        assert_eq!(t.attention, vec!["%1".to_string()]);
        assert!(t.done.is_empty());
    }

    #[test]
    fn diff_reports_new_done() {
        let mut snap = HashMap::new();
        // idle + unseen folds to done.
        let t = diff(&mut snap, &[row("%1", "idle", 1)]);
        assert_eq!(t.done, vec!["%1".to_string()]);
        assert!(t.attention.is_empty());
    }

    #[test]
    fn diff_reports_nothing_when_unchanged() {
        let mut snap = HashMap::new();
        diff(&mut snap, &[row("%1", "attention", 1)]);
        let t = diff(&mut snap, &[row("%1", "attention", 1)]);
        assert!(t.attention.is_empty());
        assert!(t.done.is_empty());
    }

    #[test]
    fn diff_reports_done_again_after_cycling_through_working() {
        let mut snap = HashMap::new();
        let t1 = diff(&mut snap, &[row("%1", "idle", 1)]);
        assert_eq!(t1.done, vec!["%1".to_string()]);
        let t2 = diff(&mut snap, &[row("%1", "working", 0)]);
        assert!(t2.done.is_empty());
        let t3 = diff(&mut snap, &[row("%1", "idle", 1)]);
        assert_eq!(t3.done, vec!["%1".to_string()]);
    }

    #[test]
    fn diff_drops_absent_pane_from_snapshot() {
        let mut snap = HashMap::new();
        diff(&mut snap, &[row("%1", "working", 0)]);
        assert!(snap.contains_key("%1"));
        diff(&mut snap, &[row("%2", "working", 0)]);
        assert!(!snap.contains_key("%1"));
        assert!(snap.contains_key("%2"));
    }

    #[test]
    fn attention_body_with_and_without_message() {
        assert_eq!(attention_body("s:w", ""), "s:w");
        assert_eq!(attention_body("s:w", "needs permission"), "s:w — needs permission");
    }

    #[test]
    fn done_summary_single_event() {
        let (title, body) = done_summary(&[event("s:w")], 60);
        assert_eq!(title, "✓ claude done");
        assert_eq!(body, "s:w");
    }

    #[test]
    fn done_summary_many_all_fit() {
        let events = [event("a:1"), event("b:2"), event("c:3")];
        let (title, body) = done_summary(&events, 60);
        assert_eq!(title, "✓ 3 agents done");
        assert_eq!(body, "a:1, b:2, c:3");
    }

    #[test]
    fn done_summary_width_overflow_truncates_with_more_marker() {
        let events = [
            event("alpha:one"),
            event("bravo:two"),
            event("charlie:three"),
            event("delta:four"),
        ];
        let (_title, body) = done_summary(&events, 24);
        assert!(body.contains(" +"), "marker present: {body}");
        assert!(body.ends_with("more"), "marker at end: {body}");
        assert!(body.chars().count() <= 24, "body within width: {body}");

        // shown + omitted == number of events.
        let omitted: usize = body
            .rsplit_once('+')
            .and_then(|(_, rest)| rest.trim_end_matches(" more").trim().parse().ok())
            .expect("parse omitted count");
        let shown = body.split(',').count();
        assert_eq!(shown + omitted, events.len());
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
}
