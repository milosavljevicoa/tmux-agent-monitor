---
status: done
completed: 2026-11-29
scope: notify-rework
spec: 01-notifier-engine
---

# Spec 01 — Notifier engine, persisted attention message, stamp-only hook

## Goal

Create the always-on notifier engine (`src/notify.rs`) that owns desktop dispatch, persist the attention message on `PaneState`, and strip dispatch out of the `notify` hook so it only reclassifies and stamps state.

## Context

This spec bundles the tightly-coupled core of the rework: the moved I/O helpers (`is_focused`, `dispatch`, `have`, …), the `set_attention(pane, Option<&str>)` signature change, and the new `message` field flow through all three files below and cannot be reviewed independently. The TUI wiring that *calls* the engine's public API is a separate spec (spec 02).

### Files and anchors to read first

- `src/hooks.rs` — current `notify` body is `src/hooks.rs:82-123`; the helpers to move out are `is_focused` / `focus_flags_match` (`src/hooks.rs:144-158`), `dispatch` (`src/hooks.rs:160-184`), `escape_dq` (`src/hooks.rs:186-189`), `have` (`src/hooks.rs:191-200`), `is_executable` (`src/hooks.rs:202-213`), and the `focus_flags_match_parity` test (`src/hooks.rs:493-501`). `reclassify` (`src/hooks.rs:70-76`) and `read_stdin_message` (`src/hooks.rs:127-139`) STAY.
- `src/state.rs` — `PaneState` struct is `src/state.rs:16-30`; setters `set_working`/`set_seen`/`set_attention`/`set_done` are `src/state.rs:104-135`; tests to update are `pane_state_json_round_trip` (`:192-204`), `save_then_load_returns_saved_value` (`:216-230`), `setters_stamp_expected_fields` (`:262-283`).
- `src/status.rs:60` — `effective_status(status: &str, unseen: u8) -> &str` folds `idle+unseen` → `done`.
- `src/collect.rs:14-24` — `Row` struct (fields `pane_id`, `session`, `win_name`, `status`, `unseen`, `agent`, …). Note the engine computes `loc` live via `tmux::display_message`, not from `Row`.
- `src/tmux.rs` — `show_option(opt, default)` (`:91`), `display_message(target, fmt)` (`:61`), `tmux()` (`:37`).
- `src/config.rs` — existing constants and the `attention_ttl()` option-parse pattern (`:25-30`).

### Cross-file contracts this spec establishes (consumed by spec 02)

- `state::set_attention(pane_id: &str, message: Option<&str>)` — new signature.
- `PaneState.message: Option<String>` — new field.
- `notify::Notifier` public API:
  - `Notifier::new(window: std::time::Duration) -> Notifier`
  - `Notifier::seed(&mut self, rows: &[crate::collect::Row])` — snapshot only, fires nothing.
  - `Notifier::on_tick(&mut self, rows: &[crate::collect::Row], now: std::time::Instant)` — diff, dispatch attention immediately, coalesce done.
- `config::NOTIFY_WINDOW_DEFAULT_SECS: f64 = 15.0`.

### Design decisions

- Attention is urgent → one immediate alert per newly-attention pane. Done is noisy → coalesced into one summary per window (default 15s).
- The master switch `@agent_monitor_notify` (default `"on"`) gates all dispatch. When off, the snapshot is still updated and `pending`/`window_since` are cleared, so flipping it on later does not replay old transitions.
- Focus-suppression (`is_focused`) is checked at detection time for both attention and done (accepted: a pane focused after capture but before flush may still appear in the done summary).
- A pane cycling done→working→done must notify done twice; the snapshot update in `diff` makes this work.
- The attention message cannot reach the TUI via hook stdin, so it is persisted on `PaneState` by the hook and read back by the engine.

## Out of scope

- Any edit to `src/tui.rs` or `src/main.rs` (spec 02).
- Docs (spec 03).
- Removing the dead `last_notify_state` / `last_notify_ts` fields on `PaneState` — leave as-is.
- Changing `reclassify`, `read_stdin_message`, the focus-hook registration, or the settings.json installer code in `hooks.rs`.

## Steps

### 1. `src/config.rs`

- Add `pub const NOTIFY_WINDOW_DEFAULT_SECS: f64 = 15.0;` with a doc comment noting it is the default for the tmux option `@agent_monitor_notify_window`, read via `tmux::show_option` and parsed like `@agent_monitor_refresh`.

### 2. `src/state.rs` — persist the attention message

- Add field to `PaneState`:
  ```rust
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub message: Option<String>,
  ```
- Change `set_attention` to `pub fn set_attention(pane_id: &str, message: Option<&str>)` and store `st.message = message.map(str::to_string);` (keep the existing state/unseen/ts stamps).
- In `set_working` and `set_done`, set `st.message = None;`.
- Leave `set_seen` untouched (it must not clear `message`).
- Update tests:
  - `pane_state_json_round_trip` and `save_then_load_returns_saved_value` — add `message: None` (or a `Some(...)`) to the struct literals.
  - `setters_stamp_expected_fields` — update the `set_attention("%3")` call to `set_attention("%3", None)` (or `Some(...)`).
  - Add a test: `set_attention(pane, Some("needs permission"))` persists `message == Some("needs permission")`; a following `set_working(pane)` and `set_done(pane)` each clear it to `None`; and `set_seen(pane)` leaves a set `message` untouched.

### 3. `src/notify.rs` (NEW) — engine + moved helpers

- Move these functions verbatim from `hooks.rs` into this file (private is fine): `is_focused`, `focus_flags_match`, `dispatch`, `escape_dq`, `have`, `is_executable`. Move the `focus_flags_match_parity` test into this file's `#[cfg(test)] mod tests`. Add the imports these need (`std::fs`, `std::path::Path`, `std::process::Command`, `crate::tmux`).
- Define the engine:
  ```rust
  struct DoneEvent { pane_id: String, agent: String, loc: String } // loc = "session:window_name"

  pub struct Notifier {
      snapshot: std::collections::HashMap<String, String>, // pane_id -> last effective status
      pending: Vec<DoneEvent>,
      window_since: Option<std::time::Instant>,
      window: std::time::Duration,
  }
  ```
- `pub fn new(window: Duration) -> Notifier` — empty snapshot/pending, `window_since = None`.
- `pub fn seed(&mut self, rows: &[crate::collect::Row])` — for every row set `snapshot[pane_id] = effective_status(&row.status, row.unseen)`. Fire nothing.
- `pub fn on_tick(&mut self, rows: &[Row], now: Instant)` — in order:
  1. `let enabled = tmux::show_option("@agent_monitor_notify", "on") == "on";`
  2. `let t = diff(&mut self.snapshot, rows);` (updates snapshot for all rows, drops absent panes).
  3. If `!enabled`: `self.pending.clear(); self.window_since = None;` and `return`.
  4. For each `pane_id` in `t.attention`: if `is_focused(&pane_id)` skip; else `loc = tmux::display_message(&pane_id, "#{session_name}:#{window_name}").unwrap_or_default()`, `agent = tmux::display_message(&pane_id, "#{pane_current_command}")` with fallback `"Agent"` when empty/none, `message = state::load(&pane_id).message.unwrap_or_default()`; `dispatch(&format!("⚠ {agent} needs you"), &attention_body(&loc, &message))`.
  5. For each `pane_id` in `t.done`: if `is_focused(&pane_id)` skip; else build a `DoneEvent` (same `loc` / `agent` display_message calls), push to `self.pending`; if `self.window_since.is_none()` set it to `Some(now)`.
  6. Flush: if `let Some(since) = self.window_since` and `now.duration_since(since) >= self.window`: `let (title, body) = done_summary(&self.pending, 60); dispatch(&title, &body); self.pending.clear(); self.window_since = None;`.
- Pure helpers (no I/O), each unit-tested:
  - `fn diff(snapshot: &mut HashMap<String, String>, rows: &[Row]) -> Transitions` where `struct Transitions { attention: Vec<String>, done: Vec<String> }`. For each row: `eff = effective_status(&row.status, row.unseen)`; if `eff != snapshot.get(pane_id)` AND `eff` is `"attention"` or `"done"`, push `pane_id` to the matching list; then `snapshot.insert(pane_id, eff)`. After the loop, remove snapshot keys whose pane_id is not present in `rows`.
  - `fn attention_body(loc: &str, message: &str) -> String` — `loc`, plus ` — <message>` when `message` is non-empty.
  - `fn done_summary(events: &[DoneEvent], width: usize) -> (String, String)` — one event → `("✓ <agent> done", "<loc>")`. Many events → title `"✓ <n> agents done"`; body is the comma-joined (`", "`) `loc` list, including as many whole locations as fit within `width` columns. If one or more locations are omitted, append a ` +<k> more` marker where `<k>` is the count of omitted locations, keeping the whole body (list + marker) within `width`. If not even the first location plus its marker fits, the body is just `"+<n> more"`. Count every location so the total shown-plus-omitted always equals the number of events.
- Keep the engine impl and its tests in this file. Add `use crate::{collect::Row, state, status::effective_status, tmux};` and the `std` imports as needed.

### 4. `src/hooks.rs` — strip dispatch, keep stamp

- Rewrite `notify(event)` to: `$TMUX_PANE` guard → `read_stdin_message()` → `reclassify` → stamp, then return. The stamp becomes:
  ```rust
  match event {
      "attention" => state::set_attention(&pane, (!message.is_empty()).then_some(message.as_str())),
      "done" => state::set_done(&pane),
      _ => return,
  }
  ```
  Remove the master-switch gate, focus-suppression, compose, and `dispatch` call (old steps 2–4).
- Delete the moved functions from `hooks.rs`: `is_focused`, `focus_flags_match`, `dispatch`, `escape_dq`, `have`, `is_executable`, and the `focus_flags_match_parity` test. Remove now-unused imports (e.g. `std::path::Path`) only if the installer code no longer uses them — verify before deleting.
- Update the module-level doc comment and the `notify` doc comment to say it only stamps state (no longer fires a notification; dispatch lives in the sidebar).

## Acceptance criteria

- `cargo build` and `cargo test` pass with no warnings introduced by this spec.
- `PaneState` has a `message: Option<String>` field (serde `default` + `skip_serializing_if`), round-trips, and is omitted from JSON when `None`.
- `state::set_attention` has signature `(pane_id: &str, message: Option<&str>)`; a state test proves `set_attention(.., Some(m))` persists `message`, `set_working`/`set_done` clear it, and `set_seen` preserves it.
- `src/notify.rs` exists with `Notifier::new/seed/on_tick` public, and the moved helpers private.
- Unit tests exist in `notify.rs` for: `diff` (new attention reported; new done reported; unchanged status reported neither; done→working→done reports done twice; a pane absent from `rows` is dropped from the snapshot), `attention_body` (with and without message), `done_summary` (single; many that all fit; and the width-overflow case yielding a truncated list with a `+<k> more` marker whose shown+omitted count equals the number of events), and the moved `focus_flags_match_parity`.
- `hooks.rs` no longer contains `dispatch`/`is_focused`/`have`/`escape_dq`/`is_executable`/`focus_flags_match`; `reclassify` and `read_stdin_message` and all installer/focus-hook code remain; `reclassify_*` tests still pass.
- `cargo build` confirms no other caller of `set_attention` remains with the old arity (the only in-crate caller is `hooks::notify`; the TUI caller is added in spec 02).

## Dependencies

None. (Spec 02 depends on this one.)
