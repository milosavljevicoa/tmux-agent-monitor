---
status: done
completed: 2026-11-29
---

# Spec 02 — Write path: subagent hooks (spawn + completion), reset-on-turn, installer matchers, dispatch, docs

## Goal
Add the `hook subagent` (spawn) and `hook subagent-done` (completion) write paths, clear the list on the parent's next turn, install the `PreToolUse`/`Task` and `PostToolUse`/`Task` Claude hooks (each with a per-group matcher), wire the subcommands into `main.rs`, and document it.

## Context

Read these first:
- `src/hooks.rs` — the write/integration path and the `settings.json` installers. You will add `run_subagent()` and `run_subagent_done()`, a one-line change to `run_working()`, and extend the installer to support a per-group `matcher` and two new entries.
- `src/main.rs` — subcommand dispatch and `usage()`. You will add two match arms and two usage lines.
- `docs/claude-hooks.md` — the install table and a new subagent-monitoring section.
- Spec 01 (`specs/sidebar-subagents/spec-01-data-layer.md`) — defines `state::append_subagent(pane_id, id, kind, desc)`, `state::complete_subagent(pane_id, id)` and `state::clear_subagents(pane_id)`, which this spec consumes. This spec MUST be implemented after spec 01 is merged.

### How Claude Code delivers the signal (verified against current Claude Code)
- `PreToolUse` fires with `tool_name == "Task"` when an agent spawns a subagent. The hook JSON on stdin carries a top-level `tool_use_id` plus `tool_input` with `subagent_type`, `description`, `prompt` (and optional `model`, `run_in_background`, `isolation`).
- `PostToolUse` fires with `tool_name == "Task"` when a foreground Task returns (i.e. the subagent finished). It carries the SAME top-level `tool_use_id` as the matching `PreToolUse`, so a spawn correlates with its completion by that id.
- `run_in_background: true` Tasks are HIDDEN: `PostToolUse` timing for background Tasks is undocumented (it may fire at spawn), and a backgrounded subagent is explicitly not blocking the parent. `run_subagent` no-ops when `tool_input.run_in_background` is `true`, so no `start` is ever recorded for them.
- `$TMUX_PANE` is available to the hook command and always points to the TOP-LEVEL pane (the existing four hooks already depend on this). There is no reliable parent-pane mapping, so nested subagents land flat under the top-level pane — accepted, documented limitation.
- `UserPromptSubmit` fires only on real user turns (not subagent turns). The existing `hook working` path clears the whole subagent list there, serving as a SAFETY NET for any `done` that was never delivered (e.g. the agent was interrupted mid-subagent).
- Every hook subcommand must stay non-fatal (exit 0) so it can never block the agent.

### Existing helpers to reuse (already in `hooks.rs`)
- `tmux_pane() -> Option<String>` — `$TMUX_PANE` or `None` when empty/unset.
- `read_stdin_message()` — reads the hook JSON from stdin best-effort and pulls `.message`. Your `run_subagent`/`run_subagent_done` need `tool_name`, the top-level `tool_use_id`, and `tool_input.*` instead, so read stdin and parse the JSON yourself the same best-effort way (empty/parse-fail → no-op). Keep `read_stdin_message` as is.
- `const MARKER: &str = "tmux-agent-monitor"` — embedded in every command we add; the idempotent clean and uninstall match our entries by this substring.

### settings.json contract (the shape you must emit)
The four existing hooks (`Stop`, `Notification`, `PermissionRequest`, `UserPromptSubmit`) are emitted with NO matcher:
```json
{ "hooks": [ { "type": "command", "command": "<exe> ... # tmux-agent-monitor" } ] }
```
The TWO new entries are matched by tool name:
```json
{ "matcher": "Task", "hooks": [ { "type": "command", "command": "<exe> hook subagent # tmux-agent-monitor" } ] }
{ "matcher": "Task", "hooks": [ { "type": "command", "command": "<exe> hook subagent-done # tmux-agent-monitor" } ] }
```
— the first under event `PreToolUse`, the second under event `PostToolUse`. The other four entries must stay exactly as they are (no matcher). Removal/idempotency keys off the `MARKER` substring in the command, which already iterates all events/groups — verify it still removes both new entries and drops the now-empty `PreToolUse`/`PostToolUse` groups.

## Out of scope
- `state.rs` `append_subagent` / `complete_subagent` / `clear_subagents` internals and the on-disk format (spec 01 owns them).
- `collect.rs` `Row.subagents` (spec 01).
- `tui.rs` bullet rendering and `docs/sidebar.md` (spec 03).

## Steps

1. **`hooks.rs` — `run_subagent()` (PreToolUse/Task).**
   - Return immediately if `tmux_pane()` is `None` (empty/unset `$TMUX_PANE`).
   - Read the Claude hook JSON from stdin best-effort (same pattern as `read_stdin_message`: read to a string; on read/parse failure, no-op/return).
   - Parse the JSON into a `serde_json::Value`. Require `tool_name == "Task"`; if it is missing or any other value, no-op (defensive — the matcher already filters, but this guards manual/misconfigured calls).
   - If `tool_input.run_in_background` is `true`, no-op (background subagents are hidden).
   - Extract the top-level `tool_use_id` as the `id`, falling back to `""` when missing (such an entry never auto-clears and relies on the next-turn reset).
   - Extract `tool_input.subagent_type` as the `kind`, falling back to `"subagent"` when missing or empty; extract `tool_input.description` as `desc`, falling back to `""`.
   - Call `state::append_subagent(&pane, id, kind, desc)`.
   - Keep it non-fatal (returns `()`, never panics).

2. **`hooks.rs` — `run_subagent_done()` (PostToolUse/Task).**
   - Return immediately if `tmux_pane()` is `None`.
   - Read + parse stdin best-effort the same way; require `tool_name == "Task"` (defensive).
   - Extract the top-level `tool_use_id`; if missing or empty, no-op (nothing to correlate).
   - Call `state::complete_subagent(&pane, id)`.
   - Non-fatal, never panics.

3. **`hooks.rs` — reset on the next turn.** In `run_working()`, AFTER `state::set_working(&pane)`, add `state::clear_subagents(&pane);`. Do the clear here in `run_working()`, NOT inside `state::set_working()` — the setter must stay single-purpose (it is unit-tested as a pure stamp in `state.rs`). This is the safety net for any missed `done`.

4. **`hooks.rs` — installer: support an optional per-group matcher and two new entries.**
   - Change `install_entries(exe)` from `[(&'static str, String); 4]` to carry an optional matcher per entry and return SIX entries, e.g. `[(&'static str, Option<&'static str>, String); 6]`: the four existing entries with `None`, plus `("PreToolUse", Some("Task"), format!("{exe} hook subagent # {MARKER}"))` and `("PostToolUse", Some("Task"), format!("{exe} hook subagent-done # {MARKER}"))`.
   - Update `transform_install` to use the new tuple shape: build `events` from the first tuple element (now possibly containing `"PreToolUse"`/`"PostToolUse"`), keep the idempotent `clean_group` loop and the optional `prune` block unchanged, and pass the matcher through when appending.
   - Extend `append_entry` to accept an optional matcher: when `Some(m)`, emit `{ "matcher": m, "hooks": [ { "type": "command", "command": command } ] }`; when `None`, emit the existing `{ "hooks": [ ... ] }` with NO matcher. (Rename/extend the signature; it has one caller.)
   - Do NOT touch `clean_group`, `drop_empty_groups`, or `transform_uninstall` logic — they match by `MARKER` substring in `command` and iterate all events/groups, so they already remove the new entries and drop the emptied groups. Verify this holds for BOTH new events.

5. **`main.rs` — dispatch + usage.**
   - Add, in the non-fatal hook section (so they always exit 0):
     - `["hook", "subagent"] => { hooks::run_subagent(); Ok(ExitCode::SUCCESS) }`
     - `["hook", "subagent-done"] => { hooks::run_subagent_done(); Ok(ExitCode::SUCCESS) }`
   - Add `agent-monitor hook subagent` and `agent-monitor hook subagent-done` to the module doc-comment usage list and to the `usage()` string.

6. **`docs/claude-hooks.md`.**
   - Add two rows to the "What gets installed" table:
     - `PreToolUse` (matcher `Task`) → `agent-monitor hook subagent` → "record spawned subagents under the parent pane".
     - `PostToolUse` (matcher `Task`) → `agent-monitor hook subagent-done` → "mark a subagent finished so it stops showing".
   - Add a short "Subagent monitoring" section: each `Task` spawn appends a `start` line (keyed by `tool_use_id`) to a per-pane `pane-<id>.subagents` append-log keyed by `$TMUX_PANE`, and each completion appends a `done` line; the reader subtracts completed entries so only RUNNING subagents show; subagents have ONE visible state only (a finished subagent disappears); `run_in_background` subagents are hidden; the list is also cleared at the parent's next turn by the `UserPromptSubmit` → `hook working` path as a safety net for any missed completion; documented limitation — nested subagents appear FLAT under the top-level agent because Claude Code hooks give no reliable parent-pane mapping and `$TMUX_PANE` always points to the top-level pane.

7. **Unit tests (in `hooks.rs`'s test module).**
   - `run_subagent` extracts `id` + `kind` + `desc` from a representative `Task` `PreToolUse` JSON and records one running entry. (Drive stdin indirectly: either factor the JSON→(id,kind,desc) extraction into a pure helper you can test directly, or set `TMUX_PANE` + `CM_STATE_DIR` and verify `state::load_subagents` — a pure extraction helper is cleaner and avoids stdin/env coupling. If you add a helper, keep `run_subagent` a thin wrapper over it.)
   - `run_in_background == true` is a no-op (nothing recorded / the extraction helper returns `None`).
   - a non-`Task` `tool_name` is a no-op (both `run_subagent` and `run_subagent_done`).
   - `subagent_type` missing/empty falls back to `"subagent"`; `description` missing falls back to `""`.
   - `run_subagent_done` extracts the `tool_use_id` and records a `done`; a `start` followed by its matching `done` leaves no running subagent (verify via `state::load_subagents`, or via the extraction helper returning the id).
   - install output contains a `PreToolUse` group AND a `PostToolUse` group, each whose object has `"matcher": "Task"` and whose command bears the `MARKER` and `"hook subagent"` / `"hook subagent-done"` respectively.
   - install remains idempotent: a second `transform_install` does not duplicate either new entry (still exactly one each). The existing per-event idempotency assertions stay green.
   - the existing `install_adds_four_events` test is updated to reflect that `PreToolUse` and `PostToolUse` are now installed too (six events), without weakening the "exactly one entry per event" guarantees.
   - uninstall removes BOTH new entries and drops the now-empty `PreToolUse` and `PostToolUse` groups (extend the existing uninstall test or add one).

## Acceptance criteria
- `cargo build` and `cargo test` pass.
- `agent-monitor hook subagent` with `$TMUX_PANE` set and a `Task` `PreToolUse` JSON on stdin records a running subagent (`start` line) via `state::append_subagent`; with `$TMUX_PANE` empty, `tool_name != "Task"`, or `run_in_background == true`, it does nothing. It always exits 0.
- `agent-monitor hook subagent-done` with `$TMUX_PANE` set and a `Task` `PostToolUse` JSON records the completion via `state::complete_subagent` so the matching subagent stops showing; missing `tool_use_id` or `$TMUX_PANE` empty → no-op. It always exits 0.
- `run_working()` clears the pane's `.subagents` file after stamping working; `state::set_working()` itself is unchanged.
- `install-hooks` writes a fifth and sixth entry — `{ "matcher": "Task", ... "hook subagent ... # tmux-agent-monitor" }` under `PreToolUse` and the analogous `hook subagent-done` under `PostToolUse`; the other four entries keep NO matcher; install is idempotent and `uninstall-hooks` removes both and drops the empty groups.
- `main.rs` dispatches `["hook", "subagent"]` and `["hook", "subagent-done"]` non-fatally; `usage()` and the module doc list both.
- `docs/claude-hooks.md` documents the two new install-table rows and a subagent-monitoring section covering the per-pane append-log, start/done reconciliation (running-only), one-visible-state, hidden background subagents, reset-on-next-turn safety net, and the flat-nesting limitation.

## Dependencies
Spec 01 (consumes `state::append_subagent`, `state::complete_subagent`, and `state::clear_subagents`).
