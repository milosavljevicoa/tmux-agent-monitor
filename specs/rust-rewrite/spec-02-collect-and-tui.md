---
status: done
completed: 2026-11-29
---

# Spec 02 — Read/display path: collect + TUI + jump

## Goal
Implement the read-only data source (`collect`) and the ratatui sidebar (`tui`) with its jump behavior, giving behavior parity with `collect.sh`, `tui.sh`, and `jump.sh`.

## Context

This is the read/display half of the app: it reads tmux + per-pane state (never writes state except clearing `unseen` on jump) and renders the sidebar. Read these bash files for exact parity:
- `scripts/collect.sh` — the TSV data source and status precedence.
- `scripts/tui.sh` — width adaptation, layout, keys, refresh-on-tick-only, session grouping, selection marker, footer hint.
- `scripts/jump.sh` — jump/switch-client/select-pane behavior.

### Depends on spec 01 contracts
Use these from spec 01 without reimplementing them:
- `tmux::list_panes` / the `-F` runner, `tmux::display_message`, `tmux::switch_client`, `tmux::select_pane`, `tmux::list_clients`, `tmux::show_option`, `tmux::set_hook`, `tmux::show_hooks`.
- `status::title_status`, `status::title_text`, `status::effective_status`, `status::icon`, `status::badge`, `IconMode`, and the shared status→(glyph,label,color) mapping.
- `state::load`, `state::gc`, `state::fresh`, `state::now`, `state::set_seen` (used by jump to clear unseen), `CM_AGENTS_DEFAULT`, attention TTL.

### collect — exact status precedence (from collect.sh, DO NOT reorder)
For each pane whose `pane_current_command` is in the agent list:
1. If title glyph (`title_status`) == `Working` → `working`. (This self-heals a stale attention flag.)
2. Else if stamped `state == "attention"` AND its `ts` is fresh (`fresh(ts)` within TTL) → `attention`.
3. Else if title glyph == `Idle` → `idle`.
4. Else if a stamped `state` exists (non-empty) → that stamped state.
5. Else → `running`.

- Agent list: `tmux::show_option("@agent_monitor_commands", "")`; if empty, use `CM_AGENTS_DEFAULT`. Match `pane_current_command` against the space-separated set (whole-word membership, like the bash `case " $AGENTS " in *" $cmd "*)`).
- The canonical tmux format (from spec 01) is exactly:
  `#{pane_current_command}\t#{pane_id}\t#{session_name}\t#{window_index}\t#{window_name}\t#{pane_title}`
  Parse defensively (fields may contain unexpected content; split on tab, tolerate short lines).
- Row shape: `pane_id, session, win_index, win_name, status, unseen, agent, display_title` where `display_title = title_text(title)` and `unseen` comes from state (default 0).
- Sort by session name, then window index (numeric).
- Expose a `fn collect() -> Vec<Row>` for the TUI, and the `collect` subcommand (spec 04 dispatches it) prints the rows as TSV in the same column order (debug escape hatch).

### TUI — layout & behavior parity (from tui.sh)
- Use `crossterm` raw mode + alternate screen; draw with `ratatui`. ratatui handles the no-flicker redraw the bash did by hand.
- Config at startup: `refresh = show_option("@agent_monitor_refresh", "1.5")` (seconds, may be fractional), `icons = show_option("@agent_monitor_icons", "unicode")` → `IconMode`.
- Width adaptation (terminal cols):
  - wide when `cols >= 52` → show full badge ("ICON LABEL").
  - show the agent tag when `cols >= 40`.
  - narrower → icon-only.
  - footer hint: `cols >= 34` → `j/k move · ↵ jump · r · q`, else `j/k ↵ q`.
- Header line: `Agents` (bold cyan) + `N active` (dim). Separator rule line.
- Rows grouped under a bold session header (printed when the session changes). Selected row gets a `›` marker. Agent name shown as a dim/magenta tag. Title truncated with an ellipsis (`…`) to fit the remaining width. Empty state: `Waiting for agents…`.
- Keys: `j`/`↓` and `k`/`↑` move selection (clamp to list bounds); `Enter` jump to selected; `r` manual refresh; `q`/`Q` quit.
- Refresh model: rebuild the pane list ONLY on the timer tick (every `refresh` seconds) and on manual `r` — NEVER on navigation keypresses. Navigation only re-renders from the cached list. Selection index clamps when the list shrinks.
- On each refresh/tick: call `state::gc(live_ids)` to drop orphan state files (collect already lists live panes; pass their ids).
- On startup, register the focus hook ONCE. The focus-hook registration logic itself lives in spec 03 (`hooks::install_focus_hook`); the TUI just calls it at startup. (If spec 03 is not yet merged, call a stub or guard the call — but prefer landing spec 03 first; see Dependencies.)

### jump — behavior parity (from jump.sh)
`fn jump(pane_id)`:
1. `target = display_message(pane_id, "#{session_name}:#{window_index}")`; bail if empty.
2. `state::set_seen(pane_id)` — clear `unseen`.
3. If `$TMUX` is set (running inside tmux): `switch-client -t <target>` on the current client.
4. Else (normal sidebar case, outside tmux): pick the most-recently-active client via `list_clients()` → parse `#{client_activity} #{client_name}`, sort by activity descending, take the first client name → `switch-client -c <client> -t <target>`.
5. `select-pane -t <pane_id>`.
All tmux calls best-effort / non-fatal.

## Out of scope
- Writing/stamping authoritative state beyond clearing `unseen` on jump (that is spec 03's hook/notify path).
- `hooks::install_focus_hook` implementation and the Claude settings.json installers (spec 03).
- `main.rs` dispatch (spec 04) — but ensure `collect()` and a `run_tui()` entry are callable so spec 04 can wire them.
- README/docs/CHANGELOG, deleting bash (spec 04).

## Steps
1. Write `src/collect.rs`: agent-list resolution, the per-pane loop with the exact 5-step precedence, row struct, sort, `collect()` API, and TSV printing for the `collect` subcommand.
2. Write `src/tui.rs`: crossterm setup/teardown, ratatui draw with width adaptation, session grouping, selection marker, footer, the tick-vs-keypress refresh loop, `state::gc` per tick, focus-hook registration at startup, and the `jump` function.
3. Make the TUI reuse spec 01's status→(glyph,label,color) mapping for ratatui `Style`s (do not hardcode a second copy of the glyph/color table).
4. Ensure `cargo build` and `cargo test` pass.

## Acceptance criteria
- `cargo build` succeeds; `cargo test` passes.
- Unit tests cover the status precedence in `collect` (pure portion): extract the precedence into a testable function taking `(title_status, stamped_state, ts_fresh, unseen)` → status, and test: working glyph overrides a stale `attention` stamp (self-heal); an `attention` stamp past TTL (not fresh) is ignored and falls through; a fresh `attention` stamp yields `attention`; idle glyph → `idle`; a stamped state with no glyph → that state; nothing → `running`.
- `agent-monitor collect` prints one TSV row per agent pane in the documented column order, sorted by session then window index (manual verification against a live tmux session is acceptable for the tmux-touching parts).
- The TUI launches, renders the sidebar, navigates without refetching, refreshes on tick and `r`, jumps on Enter, and quits on `q` (manual verification; tmux-touching code is not unit tested per the testing policy).

## Dependencies
- Spec 01 (core domain) must merge first.
- Spec 03 provides `hooks::install_focus_hook`, which the TUI calls at startup. Prefer merging spec 03 before wiring that call; if 02 lands first, guard/stub the call and remove the guard when 03 merges.
