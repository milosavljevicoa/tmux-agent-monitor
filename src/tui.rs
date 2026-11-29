//! The always-on ratatui sidebar. Parity with `scripts/tui.sh` (layout, width
//! adaptation, keys, tick-only refresh, session grouping) and `scripts/jump.sh`
//! (jump/switch-client/select-pane). ratatui handles the no-flicker redraw the
//! bash did by hand.
//!
//! Best run OUTSIDE tmux (e.g. a Ghostty split) so Enter switches your MAIN
//! tmux client to the selected window while this pane stays put.

use std::io::{self, Stdout};
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use crossterm::{execute, ExecutableCommand};
use ratatui::prelude::*;
use ratatui::widgets::{List, ListItem};

use crate::collect::{self, Row};
use crate::config;
use crate::hooks;
use crate::notify::Notifier;
use crate::state;
use crate::status::{self, IconMode};
use crate::tmux;

/// Entry point for the no-arg TUI (spec 04 dispatches here).
pub fn run() -> io::Result<()> {
    // Register the tmux pane-focus-in hook once (spec 03). Non-fatal.
    hooks::install_focus_hook();

    let refresh = parse_refresh(&tmux::show_option("@agent_monitor_refresh", "1.5"));
    let icons = parse_icons(&tmux::show_option("@agent_monitor_icons", "unicode"));
    let window = parse_window(&tmux::show_option("@agent_monitor_notify_window", "15"));

    // RAII guard restores the terminal on every exit path — normal return, `?`
    // error, or panic — so a failed jump or draw never leaves the user stuck.
    let mut guard = TerminalGuard::new()?;
    let app_result = App::new(refresh, icons, window).run(guard.terminal());
    // Explicit restore before returning any error, so the message is visible.
    drop(guard);
    app_result
}

/// Parse the refresh interval (seconds, possibly fractional). Falls back to 1.5s.
fn parse_refresh(s: &str) -> Duration {
    s.trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(Duration::from_secs_f64)
        .unwrap_or_else(|| Duration::from_secs_f64(1.5))
}

/// Parse the done-coalesce window (seconds, fractional ok). Falls back to the default.
fn parse_window(s: &str) -> Duration {
    s.trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(Duration::from_secs_f64)
        .unwrap_or_else(|| Duration::from_secs_f64(config::NOTIFY_WINDOW_DEFAULT_SECS))
}

/// `@agent_monitor_icons`: anything other than "ascii" → Unicode.
fn parse_icons(s: &str) -> IconMode {
    if s.trim() == "ascii" {
        IconMode::Ascii
    } else {
        IconMode::Unicode
    }
}

type Term = Terminal<CrosstermBackend<Stdout>>;

/// RAII terminal setup/teardown: raw mode + alternate screen on construction,
/// restored on drop no matter how we leave.
struct TerminalGuard {
    terminal: Term,
}

impl TerminalGuard {
    fn new() -> io::Result<Self> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen)?;
        let terminal = Terminal::new(CrosstermBackend::new(stdout))?;
        Ok(Self { terminal })
    }

    fn terminal(&mut self) -> &mut Term {
        &mut self.terminal
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        // Best-effort restore; ignore errors on the way out.
        let _ = disable_raw_mode();
        let _ = io::stdout().execute(LeaveAlternateScreen);
        let _ = self.terminal.show_cursor();
    }
}

/// The sidebar application state: the cached pane list, the selection, and the
/// refresh cadence.
struct App {
    rows: Vec<Row>,
    sel: usize,
    refresh: Duration,
    icons: IconMode,
    notifier: Notifier,
}

impl App {
    fn new(refresh: Duration, icons: IconMode, window: Duration) -> Self {
        App {
            rows: Vec::new(),
            sel: 0,
            refresh,
            icons,
            notifier: Notifier::new(window),
        }
    }

    fn run(&mut self, terminal: &mut Term) -> io::Result<()> {
        self.refresh_data();
        self.notifier.seed(&self.rows);
        let mut last_tick = Instant::now();

        loop {
            terminal.draw(|f| self.draw(f))?;

            // Only block until the next tick is due; navigation re-renders from
            // the cached list without refetching.
            let timeout = self
                .refresh
                .checked_sub(last_tick.elapsed())
                .unwrap_or(Duration::ZERO);

            if event::poll(timeout)? {
                if let Event::Key(key) = event::read()? {
                    if key.kind == KeyEventKind::Release {
                        continue;
                    }
                    match key.code {
                        KeyCode::Char('q') | KeyCode::Char('Q') => return Ok(()),
                        KeyCode::Char('j') | KeyCode::Down => self.move_down(),
                        KeyCode::Char('k') | KeyCode::Up => self.move_up(),
                        KeyCode::Enter => self.jump_selected(),
                        KeyCode::Char('r') | KeyCode::Char('R') => self.refresh_and_notify(),
                        _ => {}
                    }
                }
            }

            if last_tick.elapsed() >= self.refresh {
                self.refresh_and_notify();
                last_tick = Instant::now();
            }
        }
    }

    /// Refresh the pane list and drive the notifier off the result. Used by the
    /// tick and the `r` key; startup seeds instead, so it never fires alerts.
    fn refresh_and_notify(&mut self) {
        self.refresh_data();
        self.notifier.on_tick(&self.rows, Instant::now());
    }

    /// Rebuild the cached pane list (tick and manual `r` only). GCs orphan state
    /// files for panes no longer live, then clamps the selection.
    fn refresh_data(&mut self) {
        self.rows = collect::collect();
        let live_ids: Vec<String> = self.rows.iter().map(|r| r.pane_id.clone()).collect();
        state::gc(&live_ids);
        self.clamp_sel();
    }

    fn clamp_sel(&mut self) {
        if self.rows.is_empty() {
            self.sel = 0;
        } else if self.sel >= self.rows.len() {
            self.sel = self.rows.len() - 1;
        }
    }

    fn move_down(&mut self) {
        if !self.rows.is_empty() && self.sel + 1 < self.rows.len() {
            self.sel += 1;
        }
    }

    fn move_up(&mut self) {
        self.sel = self.sel.saturating_sub(1);
    }

    fn jump_selected(&mut self) {
        if let Some(row) = self.rows.get(self.sel) {
            jump(&row.pane_id);
        }
    }

    fn draw(&self, f: &mut Frame) {
        let area = f.area();
        let cols = area.width as usize;
        let wide = cols >= 52;
        let show_agent = cols >= 40;

        // Row 0: header; row 1: separator rule; the rest: the list; last row: footer.
        let chunks = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(1),
        ])
        .split(area);

        self.draw_header(f, chunks[0]);
        self.draw_rule(f, chunks[1], cols);
        self.draw_list(f, chunks[2], cols, wide, show_agent);
        self.draw_footer(f, chunks[3], cols);
    }

    fn draw_header(&self, f: &mut Frame, area: Rect) {
        let line = Line::from(vec![
            Span::styled(
                " Agents",
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
            Span::styled(
                format!("{} active", self.rows.len()),
                Style::default().add_modifier(Modifier::DIM),
            ),
        ]);
        f.render_widget(line, area);
    }

    fn draw_rule(&self, f: &mut Frame, area: Rect, cols: usize) {
        let rule: String = "─".repeat(cols);
        f.render_widget(
            Line::from(Span::styled(
                rule,
                Style::default().add_modifier(Modifier::DIM),
            )),
            area,
        );
    }

    fn draw_footer(&self, f: &mut Frame, area: Rect, cols: usize) {
        let hint = if cols >= 34 {
            "j/k move · ↵ jump · r · q"
        } else {
            "j/k ↵ q"
        };
        f.render_widget(
            Line::from(vec![
                Span::raw(" "),
                Span::styled(hint, Style::default().add_modifier(Modifier::DIM)),
            ]),
            area,
        );
    }

    fn draw_list(&self, f: &mut Frame, area: Rect, cols: usize, wide: bool, show_agent: bool) {
        if self.rows.is_empty() {
            let text = trunc("Waiting for agents…", cols.saturating_sub(2));
            f.render_widget(
                Line::from(vec![
                    Span::raw(" "),
                    Span::styled(text, Style::default().add_modifier(Modifier::DIM)),
                ]),
                area,
            );
            return;
        }

        // Build list items, inserting a bold session header whenever the session
        // changes. The `›` marker is baked into each row line (see `row_line`),
        // so no ListState highlight is needed.
        let mut items: Vec<ListItem> = Vec::new();
        let mut prev_session: Option<&str> = None;

        for (i, row) in self.rows.iter().enumerate() {
            if prev_session != Some(row.session.as_str()) {
                let header = trunc(&row.session, cols.saturating_sub(2));
                items.push(ListItem::new(Line::from(vec![
                    Span::raw(" "),
                    Span::styled(header, Style::default().add_modifier(Modifier::BOLD)),
                ])));
                prev_session = Some(row.session.as_str());
            }
            items.push(ListItem::new(self.row_line(row, i, cols, wide, show_agent)));
            for (kind, desc) in &row.subagents {
                items.push(ListItem::new(subagent_line(kind, desc, cols)));
            }
        }

        f.render_widget(List::new(items), area);
    }

    /// One pane line, matching the two `printf` layouts in tui.sh.
    fn row_line(&self, row: &Row, i: usize, cols: usize, wide: bool, show_agent: bool) -> Line<'_> {
        let eff = status::effective_status(&row.status, row.unseen);
        let (uni, ascii, label, color_ansi) = status::status_style(eff);
        let style = ansi_to_style(color_ansi);

        let mut spans: Vec<Span> = Vec::new();

        // Selection marker: `› ` on the selected row, two spaces otherwise.
        spans.push(Span::raw(" "));
        if i == self.sel {
            spans.push(Span::styled("›", Style::default().add_modifier(Modifier::BOLD)));
            spans.push(Span::raw(" "));
        } else {
            spans.push(Span::raw("  "));
        }

        let agent_len = row.agent.chars().count();

        if wide {
            // ' %sw%-2s %-18s %b\e[2m%s\e[0m' → mark, w<win>, badge(18), tag, title.
            let glyph = match self.icons {
                IconMode::Unicode => uni,
                IconMode::Ascii => ascii,
            };
            let badge = format!("{glyph} {label}");
            spans.push(Span::raw(format!("w{:<2} ", row.win_index)));
            spans.push(Span::styled(format!("{badge:<18} "), style));
            if show_agent {
                spans.push(Span::styled(
                    format!("{} ", row.agent),
                    Style::default().fg(Color::Magenta),
                ));
            }
            // title width: cols - 26 - len(agent) - 1 (bash).
            let tw = cols
                .saturating_sub(26)
                .saturating_sub(agent_len)
                .saturating_sub(1);
            spans.push(Span::styled(
                trunc(&row.display_title, tw),
                Style::default().add_modifier(Modifier::DIM),
            ));
        } else {
            // ' %s%s w%-2s %b\e[2m%s\e[0m' → mark, icon, w<win>, tag, title.
            let glyph = match self.icons {
                IconMode::Unicode => uni,
                IconMode::Ascii => ascii,
            };
            spans.push(Span::styled(glyph.to_string(), style));
            spans.push(Span::raw(format!(" w{:<2} ", row.win_index)));
            if show_agent {
                spans.push(Span::styled(
                    format!("{} ", row.agent),
                    Style::default().fg(Color::Magenta),
                ));
            }
            // title width: cols - 8 - (showagent ? len(agent)+1 : 0) (bash).
            let agent_cost = if show_agent { agent_len + 1 } else { 0 };
            let tw = cols.saturating_sub(8).saturating_sub(agent_cost);
            spans.push(Span::styled(
                trunc(&row.display_title, tw),
                Style::default().add_modifier(Modifier::DIM),
            ));
        }

        Line::from(spans)
    }
}

/// One non-selectable bullet for a currently-running subagent, indented to sit
/// under its parent agent row: `• <kind> — <desc>` with the bullet and kind in
/// magenta and the ` — <desc>` dim. The whole visible text is clipped to the
/// sidebar width so a narrow sidebar ellipsizes the description.
fn subagent_line(kind: &str, desc: &str, cols: usize) -> Line<'static> {
    const INDENT: usize = 4;

    let head = format!("• {kind}");
    let tail = format!(" — {desc}");
    let avail = cols.saturating_sub(INDENT);

    // Budget the width across head + tail together, so the ellipsis lands in
    // whichever part overflows.
    let head_w = head.chars().count().min(avail);
    let head = trunc(&head, head_w);
    let tail = trunc(&tail, avail.saturating_sub(head_w));

    Line::from(vec![
        Span::raw(" ".repeat(INDENT)),
        Span::styled(head, Style::default().fg(Color::Magenta)),
        Span::styled(tail, Style::default().add_modifier(Modifier::DIM)),
    ])
}

/// Map spec 01's ANSI color escape (from `status_style`) to a ratatui `Style`,
/// so the TUI reuses the single glyph/color table instead of duplicating it.
fn ansi_to_style(ansi: &str) -> Style {
    match ansi {
        "\x1b[36m" => Style::default().fg(Color::Cyan),
        "\x1b[1;31m" => Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        "\x1b[32m" => Style::default().fg(Color::Green),
        "\x1b[34m" => Style::default().fg(Color::Blue),
        _ => Style::default().add_modifier(Modifier::DIM), // idle / default
    }
}

/// Clip a string to `w` display columns, appending `…` when it overflows.
/// Mirrors the bash `trunc`.
fn trunc(s: &str, w: usize) -> String {
    if w == 0 {
        return String::new();
    }
    if s.chars().count() > w {
        let keep: String = s.chars().take(w - 1).collect();
        format!("{keep}…")
    } else {
        s.to_string()
    }
}

/// Switch the right client to the pane's session/window and focus it. Parity
/// with `jump.sh`. All tmux calls are best-effort / non-fatal.
pub fn jump(pane_id: &str) {
    if pane_id.is_empty() {
        return;
    }
    let Some(target) = tmux::display_message(pane_id, "#{session_name}:#{window_index}") else {
        return;
    };
    if target.is_empty() {
        return;
    }

    // Looking at it clears the "unseen" badge.
    state::set_seen(pane_id);

    if std::env::var("TMUX").map(|v| !v.is_empty()).unwrap_or(false) {
        // Inside tmux: act on the current client.
        tmux::switch_client(None, &target);
    } else {
        // Outside tmux: switch the most-recently-active client.
        if let Some(client) = most_recent_client() {
            tmux::switch_client(Some(&client), &target);
        }
    }
    tmux::select_pane(pane_id);
}

/// Pick the most-recently-active client name from `list_clients()` lines of the
/// form `#{client_activity} #{client_name}` (sort by activity descending).
fn most_recent_client() -> Option<String> {
    let lines = tmux::list_clients()?;
    lines
        .iter()
        .filter_map(|line| {
            let mut parts = line.splitn(2, ' ');
            let activity = parts.next()?.parse::<i64>().ok()?;
            let name = parts.next()?.trim().to_string();
            if name.is_empty() {
                None
            } else {
                Some((activity, name))
            }
        })
        .max_by_key(|(activity, _)| *activity)
        .map(|(_, name)| name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_refresh_fractional_and_fallback() {
        assert_eq!(parse_refresh("1.5"), Duration::from_secs_f64(1.5));
        assert_eq!(parse_refresh("2"), Duration::from_secs(2));
        // bad / non-positive / empty → default 1.5s
        assert_eq!(parse_refresh("abc"), Duration::from_secs_f64(1.5));
        assert_eq!(parse_refresh(""), Duration::from_secs_f64(1.5));
        assert_eq!(parse_refresh("0"), Duration::from_secs_f64(1.5));
        assert_eq!(parse_refresh("-3"), Duration::from_secs_f64(1.5));
    }

    #[test]
    fn parse_window_fractional_and_fallback() {
        let default = Duration::from_secs_f64(config::NOTIFY_WINDOW_DEFAULT_SECS);
        assert_eq!(parse_window("2.5"), Duration::from_secs_f64(2.5));
        assert_eq!(parse_window("15"), Duration::from_secs(15));
        // bad / non-positive / empty → default window
        assert_eq!(parse_window("abc"), default);
        assert_eq!(parse_window(""), default);
        assert_eq!(parse_window("0"), default);
        assert_eq!(parse_window("-3"), default);
    }

    #[test]
    fn parse_icons_only_ascii_is_ascii() {
        assert_eq!(parse_icons("ascii"), IconMode::Ascii);
        assert_eq!(parse_icons("unicode"), IconMode::Unicode);
        assert_eq!(parse_icons("anything"), IconMode::Unicode);
        assert_eq!(parse_icons(""), IconMode::Unicode);
    }

    #[test]
    fn trunc_clips_with_ellipsis() {
        assert_eq!(trunc("hello", 10), "hello");
        assert_eq!(trunc("hello", 5), "hello");
        assert_eq!(trunc("hello", 4), "hel…");
        assert_eq!(trunc("hello", 0), "");
    }

    fn line_text(line: &Line) -> String {
        line.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    #[test]
    fn subagent_line_has_bullet_kind_and_desc() {
        let line = subagent_line("code-reviewer", "review the auth module", 80);
        let text = line_text(&line);
        assert!(text.contains("• code-reviewer"));
        assert!(text.contains(" — review the auth module"));
    }

    #[test]
    fn subagent_line_clips_long_desc_in_narrow_sidebar() {
        let line = subagent_line("code-reviewer", "review the whole authentication module", 24);
        let text = line_text(&line);
        assert!(text.contains('…'));
        // Visible width stays within the sidebar.
        assert!(text.chars().count() <= 24);
    }

    #[test]
    fn most_recent_client_picks_highest_activity() {
        // Internal parse via the same splitting logic would require tmux; instead
        // sanity-check the sort key choice through a tiny local reimplementation.
        let lines = vec![
            "100 clientA".to_string(),
            "300 clientB".to_string(),
            "200 clientC".to_string(),
        ];
        let best = lines
            .iter()
            .filter_map(|line| {
                let mut p = line.splitn(2, ' ');
                let a = p.next()?.parse::<i64>().ok()?;
                let n = p.next()?.to_string();
                Some((a, n))
            })
            .max_by_key(|(a, _)| *a)
            .map(|(_, n)| n);
        assert_eq!(best.as_deref(), Some("clientB"));
    }
}
