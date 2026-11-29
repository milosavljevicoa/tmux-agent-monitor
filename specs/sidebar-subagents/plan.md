# Plan — sidebar-subagents

**Scope key:** `sidebar-subagents` — Show each subagent a top-level agent is *currently running* as a non-selectable bullet list under that agent in the always-on sidebar.

**Scope summary:** Top-level coding agents (claude/codex/…) run as tmux panes and are already monitored. When such an agent spawns subagents via Claude Code's Task tool, those subagents are NOT tmux panes (they run inside the parent's process), so the tmux-based `collect` can never see them. We add two Claude Code hooks matched to the `Task` tool: a `PreToolUse` hook that records each spawned subagent, and a `PostToolUse` hook that records its completion. Both carry a matching `tool_use_id`, so a spawn can be correlated with its completion. Records go into a per-pane append-only file keyed by `$TMUX_PANE`; the sidebar reads that file, subtracts completed entries, and renders each STILL-RUNNING subagent as an indented bullet `• <subagent_type> — <description>` under the parent agent row. Subagents have ONE visible state only (running); a finished subagent simply disappears. Background subagents (`run_in_background: true`) are hidden. The whole list is also cleared at the parent's NEXT user turn (the existing `UserPromptSubmit` → `hook working` path) as a safety net for any missed completion.

## Implementation plan

```
1. state.rs — per-pane subagent append-log (start/done, reconciled at read)
   - subagents_file(pane_id) -> <state_dir>/pane-<num>.subagents (mirror state_file, strip leading '%' via existing pane_num helper).
   - append_subagent(pane_id, id, kind, desc): sanitize id+kind+desc (replace '\r','\n','\t' with spaces, trim), write one line "start\tid\tkind\tdesc\n" using OpenOptions::new().create(true).append(true) (POSIX atomic append — race-safe for concurrent parallel Task spawns). Best-effort; no-op on any error.
   - complete_subagent(pane_id, id): sanitize id, append one line "done\tid\n" the same append-only way. Best-effort.
   - load_subagents(pane_id) -> Vec<(String,String)>: read file; collect "start" lines as (id, kind, desc) in file order; collect the set of ids from "done" lines; return (kind, desc) for every start whose id is NOT in the done set, preserving spawn order. Missing/unreadable file -> empty vec. Unknown line tags are ignored.
   - clear_subagents(pane_id): remove the file, best-effort.
   - gc(live_ids): in addition to deleting pane-*.json for dead panes, also delete pane-*.subagents whose id is not live. The existing gc loop strips the "pane-" prefix and a suffix; extend it to recognize BOTH ".json" and ".subagents" suffixes and apply the same liveness check.
   - Unit tests: append(start) then load round-trip; a start followed by its matching done loads as EMPTY (subagent finished); a done for a different id leaves the start visible; two sequential starts accumulate two running entries in order; sanitize collapses newlines/tabs so one spawn = one line; clear removes; load of missing file is empty; gc deletes a dead pane's .subagents but keeps a live one.

2. collect.rs — surface running subagents on Row
   - Add field `subagents: Vec<(String, String)>` to the `Row` struct.
   - In collect(), after computing each agent row, set subagents: state::load_subagents(pid).
   - Keep to_tsv() UNCHANGED (the documented 8-column TSV for the `collect` subcommand must not change; subagents are a TUI-only concern). Update the single Row construction site in collect() and any Row { .. } literals in collect.rs tests to include the new field (empty vec in tests).

3. hooks.rs — subagent write path (start + done) + reset-on-turn + installer
   - run_subagent() [PreToolUse/Task]: return immediately if $TMUX_PANE is empty/unset (reuse tmux_pane()); read the Claude hook JSON from stdin (best-effort); require tool_name == "Task" (no-op otherwise); if tool_input.run_in_background == true, no-op (background subagents are hidden); extract the top-level tool_use_id (fallback "" — such an entry simply never auto-clears and relies on the next-turn reset); extract tool_input.subagent_type (fallback "subagent") and tool_input.description (fallback ""); call state::append_subagent(&pane, id, kind, desc).
   - run_subagent_done() [PostToolUse/Task]: return if $TMUX_PANE unset; read+parse stdin best-effort; require tool_name == "Task"; extract the top-level tool_use_id, no-op if missing/empty; call state::complete_subagent(&pane, id).
   - run_working(): after state::set_working(&pane), also call state::clear_subagents(&pane) so the parent's next user turn resets its subagent list (safety net for any missed done).
   - Installer: extend install_entries() from 4 to 6 entries. The four existing entries carry NO matcher. Add two matched entries: event PreToolUse, matcher "Task", command "{exe} hook subagent # {MARKER}"; and event PostToolUse, matcher "Task", command "{exe} hook subagent-done # {MARKER}". Extend append_entry() so an entry may carry an optional matcher; when present emit {"matcher": <m>, "hooks":[...]}, else the existing {"hooks":[...]}. clean_group / transform_uninstall already match by the MARKER substring across all events/groups — verify they still remove both new entries and drop the emptied PreToolUse/PostToolUse groups.
   - Unit tests: run_subagent extracts id+kind+desc from a representative Task PreToolUse JSON; run_in_background==true is a no-op; a non-Task tool_name is a no-op; run_subagent_done extracts the id and records a done; a start+done round-trip through state leaves no running subagent; install output contains PreToolUse AND PostToolUse groups each with matcher "Task" and a command bearing the MARKER; install remains idempotent (second install does not duplicate them); uninstall removes both entries and drops the now-empty groups.

4. main.rs — dispatch + usage
   - Add match arms ["hook", "subagent"] => { hooks::run_subagent(); Ok(SUCCESS) } and ["hook", "subagent-done"] => { hooks::run_subagent_done(); Ok(SUCCESS) } in the non-fatal hook section (always exit 0 so they can never block the agent).
   - Add both subcommands to the usage() text and the module doc-comment usage list.

5. tui.rs — render subagent bullets
   - In draw_list(), after pushing each pane row's ListItem, push one ADDITIONAL ListItem per entry in row.subagents. These bullet lines are DECORATION ONLY: they are not part of self.rows, so they do not participate in `sel`/navigation (same as the existing bold session-header items). `Enter` still jumps to the parent pane; move_up/move_down/clamp_sel stay indexed over self.rows and are unchanged.
   - Bullet format: an indent, then "• <kind> — <desc>", truncated to the sidebar width via the existing trunc() (so a narrow sidebar clips the description with an ellipsis). Style: bullet/kind in magenta (match the existing agent color Color::Magenta), the " — desc" dim (Modifier::DIM). Indent so bullets sit under the parent's text (a small fixed indent is fine).
   - Add a small helper (e.g. subagent_line(kind, desc, cols) -> Line) and keep row_line() for the pane row itself unchanged except that draw_list now emits bullets after it.

6. Docs
   - docs/claude-hooks.md: add two rows to the install table — PreToolUse (matcher Task) -> "agent-monitor hook subagent" -> "record spawned subagents under the parent pane"; PostToolUse (matcher Task) -> "agent-monitor hook subagent-done" -> "mark a subagent finished so it stops showing". Add a short "Subagent monitoring" section: the per-pane pane-<id>.subagents append-log records start/done lines keyed by tool_use_id and reconciled at read time so only RUNNING subagents show; ONE visible state only (a finished subagent disappears); background subagents are hidden; the list is also cleared at the parent's next turn (UserPromptSubmit/hook working) as a safety net; documented limitation — nested subagents appear FLAT under the top-level agent (Claude Code hooks give no reliable parent id for pane mapping, and $TMUX_PANE always points to the top-level pane).
   - docs/sidebar.md: note that currently-running subagents appear as indented bullets under their parent agent row.
```

## Design decisions (from the pair-programming dialog)

```
- Subagents are invisible to tmux (they share the parent's OS process). The ONLY signal is Claude Code hooks. Verified against current Claude Code: PreToolUse fires with tool_name=="Task"; PostToolUse fires when the (foreground) Task returns, i.e. when the subagent finishes; BOTH carry a matching top-level tool_use_id, so a spawn can be correlated with its completion; tool_input carries subagent_type, description, prompt (and optional model, run_in_background, isolation); $TMUX_PANE is available to hook commands and points to the TOP-LEVEL pane (the existing four hooks already depend on this); UserPromptSubmit fires only on real user turns (not subagent turns), so it is a correct reset point.
- Product rule: show only CURRENTLY RUNNING subagents. The sidebar's job is glanceable live status, and vertical space is scarce; a finished subagent that lingers makes the sidebar lie about what is running. So a subagent appears on spawn and disappears on completion. There is still exactly ONE visible state (running) — no working/attention/idle/done tracking.
- Correlation via tool_use_id: PreToolUse (spawn) and PostToolUse (completion) carry the SAME top-level tool_use_id. We record a "start" line with that id on spawn and a "done" line with that id on completion, and reconcile at READ time (running = starts minus dones). This keeps all WRITES append-only.
- Why an append-only file (not a Vec inside pane-<id>.json): parallel Task spawns fire multiple hooks nearly simultaneously; a load-modify-save into the JSON would lose records in that race. An O_APPEND write of a single short line is atomic on POSIX local filesystems, so concurrent spawns AND completions are race-safe. We never rewrite the file in place — completion is recorded by APPENDING a "done" line, and the subtraction happens on read. Keep the subagent log a SEPARATE file from the JSON state.
- Record format: one line per event. Start: "start\ttool_use_id\tsubagent_type\tdescription". Done: "done\ttool_use_id". Sanitize every field (strip CR/LF/TAB) before writing so one event is always exactly one line and the tab split is unambiguous.
- Background subagents (run_in_background: true): HIDDEN. PostToolUse timing for background Tasks is undocumented (it may fire at spawn rather than completion), and a backgrounded subagent is explicitly not blocking the parent, so we simply do not record it. run_subagent checks tool_input.run_in_background and no-ops when true.
- Reset point / safety net: the existing hook working (UserPromptSubmit) path still clears the whole file at the parent's next turn. This covers any "done" that was never delivered — e.g. the agent was interrupted or crashed mid-subagent, leaving a "start" with no "done". set_working() itself stays a pure single-purpose state setter; do the clear in hooks::run_working() AFTER set_working().
- Bullet labels: show BOTH subagent_type and description ("• code-reviewer — review the auth module"). Narrow sidebar truncates the description with the existing trunc() ellipsis.
- Bullets are non-selectable decoration, exactly like the existing bold session headers: they are extra ListItems not present in self.rows, so selection math (sel, move_up/down, clamp_sel) is untouched and Enter still targets the parent pane.
- Nested subagents (a subagent spawning its own subagent): PreToolUse fires again but $TMUX_PANE is still the top-level pane and there is no reliable parent-pane mapping, so grandchildren appear as additional FLAT bullets under the top-level agent (and disappear on their own completion like any other). This is an accepted, documented limitation — flat is the only robust option.
- collect's TSV (the `collect` subcommand) must stay the documented 8 columns; subagents are read into Row for the TUI only and are NOT added to to_tsv().
- Installer matchers: PreToolUse/PostToolUse hooks in Claude Code settings.json use a per-group "matcher" field to filter by tool name; our two new entries must be {"matcher":"Task","hooks":[{"type":"command","command":"<exe> hook subagent # tmux-agent-monitor"}]} and the analogous one for "hook subagent-done". The other four installed hooks (Stop, Notification, PermissionRequest, UserPromptSubmit) have no matcher and must stay exactly as they are. Removal/idempotency keys off the MARKER substring in the command, which already works across all events.
- All hook subcommands must remain non-fatal (exit 0) so they can never block the agent.
```

## Risks / side-effects

PreToolUse/PostToolUse on Task run our binary once per spawn and once per completion (cheap, non-blocking, exits 0); append atomicity assumes a local filesystem; completion relies on PostToolUse firing at Task return for foreground subagents (documented tool semantics; background subagents are hidden precisely because their PostToolUse timing is undocumented); a missed "done" (interrupt/crash) is swept by the next-turn reset; nested subagents render flat under the top-level pane (documented limitation); gc must handle the new .subagents file or it leaks after a pane dies; the collect TSV output is intentionally unchanged.

**Complexity:** Medium.

## Spec decomposition

Three specs along the natural seams:

- **spec-01-data-layer** — `state.rs` subagent append-log (start/done + read-time reconciliation) + `collect.rs` `Row.subagents` population + their unit tests. Shares the on-disk record format and the `Row` contract. Depends on nothing.
- **spec-02-write-path** — `hooks.rs` `run_subagent` + `run_subagent_done` + clear-on-turn + installer matcher change (two new entries) + `main.rs` dispatch/usage + the `docs/claude-hooks.md` update. Shares the hook command strings, the MARKER, and the settings.json contract. Depends on spec-01 (consumes `append_subagent` / `complete_subagent` / `clear_subagents`).
- **spec-03-render** — `tui.rs` bullets + `docs/sidebar.md`. Depends on spec-01 (consumes `Row.subagents`).
