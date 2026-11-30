//! The single read-only data source.
//!
//! Emits one row per coding-agent pane, in column order:
//!   pane_id, session, win_index, win_name, status, unseen, agent, display_title
//! `status ∈ {working, attention, idle, running, ...stamped}`.
//! Sorted by session name, then window index (numeric).

use crate::config;
use crate::procs;
use crate::state;
use crate::status::{self, TitleStatus};
use crate::tmux;

/// One collected agent pane. Column order matches the TSV output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub pane_id: String,
    pub session: String,
    pub win_index: String,
    pub win_name: String,
    pub status: String,
    pub unseen: u8,
    pub agent: String,
    pub display_title: String,
    pub subagents: Vec<(String, String)>,
}

impl Row {
    /// TSV line in the documented column order (no trailing newline).
    fn to_tsv(&self) -> String {
        format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            self.pane_id,
            self.session,
            self.win_index,
            self.win_name,
            self.status,
            self.unseen,
            self.agent,
            self.display_title,
        )
    }
}

/// Pure status precedence, extracted for testing. Order matters — it self-heals
/// a stale attention flag. `unseen` is intentionally NOT an input: collect only
/// passes it through.
///
/// 1. working glyph → `working` (self-heals a stale attention stamp)
/// 2. attention stamp that is still fresh → `attention`
/// 3. idle glyph → `idle`
/// 4. any other stamped state → that state
/// 5. nothing → `running`
pub fn precedence(title: TitleStatus, stamped_state: Option<&str>, ts_fresh: bool) -> String {
    if title == TitleStatus::Working {
        "working".to_string()
    } else if stamped_state == Some("attention") && ts_fresh {
        "attention".to_string()
    } else if title == TitleStatus::Idle {
        "idle".to_string()
    } else if let Some(s) = stamped_state.filter(|s| !s.is_empty()) {
        s.to_string()
    } else {
        "running".to_string()
    }
}

/// Whole-word membership test against a space-separated agent list.
fn is_agent(agents: &str, cmd: &str) -> bool {
    !cmd.is_empty() && agents.split_whitespace().any(|a| a == cmd)
}

/// Resolve the agent command list: `@agent_monitor_commands` if set, else the
/// built-in default.
fn agent_list() -> String {
    let opt = tmux::show_option("@agent_monitor_commands", "");
    if opt.trim().is_empty() {
        config::agents_default()
    } else {
        opt
    }
}

/// Collect one row per agent pane, sorted by session then numeric window index.
pub fn collect() -> Vec<Row> {
    let agents = agent_list();
    let lines = tmux::list_panes(tmux::COLLECT_FORMAT).unwrap_or_default();
    // Parse defensively: tolerate short lines and extra tabs in the title field.
    let panes: Vec<Vec<&str>> = lines.iter().map(|l| l.splitn(7, '\t').collect()).collect();

    let ttys: Vec<&str> = panes
        .iter()
        .map(|p| procs::tty_key(field(p, 5)))
        .filter(|t| !t.is_empty())
        .collect();
    let foreground = procs::foreground_commands(&ttys);

    let mut rows: Vec<Row> = Vec::new();
    for pane in &panes {
        let cmd = field(pane, 0);
        let pid = field(pane, 1);
        let sess = field(pane, 2);
        let win = field(pane, 3);
        let wname = field(pane, 4);
        let tty = field(pane, 5);
        let title = field(pane, 6);

        let process_name = foreground.get(procs::tty_key(tty)).map(String::as_str);
        let Some(agent) = [process_name.unwrap_or(""), cmd]
            .into_iter()
            .find(|name| is_agent(&agents, name))
        else {
            continue;
        };

        let st = state::load(pid);
        let ts_fresh = st.ts.map(state::fresh).unwrap_or(false);
        let status = precedence(status::title_status(title), st.state.as_deref(), ts_fresh);

        rows.push(Row {
            pane_id: pid.to_string(),
            session: sess.to_string(),
            win_index: win.to_string(),
            win_name: wname.to_string(),
            status,
            unseen: st.unseen,
            agent: agent.to_string(),
            display_title: status::title_text(title).to_string(),
            subagents: state::load_subagents(pid),
        });
    }

    // Sort by session name, then window index (numeric).
    rows.sort_by(|a, b| {
        a.session
            .cmp(&b.session)
            .then_with(|| win_sort_key(&a.win_index).cmp(&win_sort_key(&b.win_index)))
    });
    rows
}

fn field<'a>(pane: &[&'a str], index: usize) -> &'a str {
    pane.get(index).copied().unwrap_or("")
}

/// Parse a window index for numeric sorting; non-numeric indexes sort last.
fn win_sort_key(win: &str) -> i64 {
    win.parse::<i64>().unwrap_or(i64::MAX)
}

/// Print collected rows as TSV (the `collect` subcommand).
pub fn print_tsv() {
    let mut out = String::new();
    for row in collect() {
        out.push_str(&row.to_tsv());
        out.push('\n');
    }
    print!("{out}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn working_glyph_overrides_stale_attention_stamp() {
        // Self-heal: a live working spinner wins even over a fresh attention stamp.
        assert_eq!(
            precedence(TitleStatus::Working, Some("attention"), true),
            "working"
        );
        // And over a stale one.
        assert_eq!(
            precedence(TitleStatus::Working, Some("attention"), false),
            "working"
        );
    }

    #[test]
    fn stale_attention_stamp_is_not_treated_as_fresh_attention() {
        // A stale attention stamp (past TTL) is ignored by the fresh-attention
        // branch (step 2). With no working/idle glyph it then falls through to
        // step 4, which passes the stamped value through. So the
        // *fresh-attention* path is what gets skipped; the stamp itself still
        // surfaces.
        assert_eq!(
            precedence(TitleStatus::Unknown, Some("attention"), false),
            "attention"
        );
        // When the title shows idle, the idle glyph (step 3) wins over the stale
        // stamp — this is the branch that truly discards the stale attention.
        assert_eq!(
            precedence(TitleStatus::Idle, Some("attention"), false),
            "idle"
        );
    }

    #[test]
    fn fresh_attention_stamp_yields_attention() {
        assert_eq!(
            precedence(TitleStatus::Unknown, Some("attention"), true),
            "attention"
        );
    }

    #[test]
    fn idle_glyph_yields_idle() {
        assert_eq!(precedence(TitleStatus::Idle, None, false), "idle");
        // Idle glyph beats a non-attention stamped state.
        assert_eq!(precedence(TitleStatus::Idle, Some("done"), false), "idle");
    }

    #[test]
    fn stamped_state_without_glyph_passes_through() {
        assert_eq!(precedence(TitleStatus::Unknown, Some("done"), false), "done");
        assert_eq!(
            precedence(TitleStatus::Unknown, Some("custom"), true),
            "custom"
        );
    }

    #[test]
    fn nothing_yields_running() {
        assert_eq!(precedence(TitleStatus::Unknown, None, false), "running");
        // An empty stamped state is treated as "no state".
        assert_eq!(precedence(TitleStatus::Unknown, Some(""), false), "running");
    }

    #[test]
    fn agent_membership_is_whole_word() {
        let agents = "claude codex gemini";
        assert!(is_agent(agents, "claude"));
        assert!(is_agent(agents, "codex"));
        assert!(!is_agent(agents, "clau"));
        assert!(!is_agent(agents, "claudex"));
        assert!(!is_agent(agents, ""));
    }
}
