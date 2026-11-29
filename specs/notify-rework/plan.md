# notify-rework — Implementation Plan

**Scope key:** `notify-rework` — Move desktop-notification dispatch out of the per-hook `notify` process and into the always-on sidebar TUI, with attention alerts firing immediately and "done" alerts coalesced into a 15s window.

**Scope summary:**
Today, desktop notifications fire from the short-lived `notify attention|done` Claude hook process (`src/hooks.rs::notify`). That process is independent per pane, so it cannot rate-limit across panes. We move all desktop dispatch into the always-on sidebar TUI (`src/tui.rs`), which already polls pane state every ~1.5s tick and computes each pane's effective status. The TUI becomes the sole notifier: each tick it diffs effective status per pane against an in-memory snapshot, fires `attention` alerts immediately (one per pane), and coalesces `done` alerts into a single summary per 15s window. The `notify` hook keeps only its reclassify + state-stamping job; its dispatch/focus/compose code moves into a new `src/notify.rs`. Consequence (accepted by the user): desktop alerts fire only while the sidebar runs, which it always does.

## Implementation plan

```
1. src/config.rs — add the done-window default constant.
   - Add `pub const NOTIFY_WINDOW_DEFAULT_SECS: f64 = 15.0;` (the default for the new tmux option `@agent_monitor_notify_window`).
   - (Optional, if clean) note that the option is read via tmux::show_option and parsed like `@agent_monitor_refresh`.

2. src/state.rs — persist the attention message so the TUI can show it.
   - Add `message: Option<String>` to `PaneState` (serde: `#[serde(default, skip_serializing_if = "Option::is_none")]`).
   - Change `set_attention` signature to `set_attention(pane_id: &str, message: Option<&str>)` and store it (`st.message = message.map(str::to_string)`).
   - `set_working` and `set_done` set `st.message = None` (a new turn / a finished turn carries no pending permission text).
   - `set_seen` leaves `message` untouched.
   - Update the existing unit tests (`pane_state_json_round_trip`, `setters_stamp_expected_fields`, `save_then_load_returns_saved_value`) to the new field/signature; add a test that `set_attention` persists the message and `set_working`/`set_done` clear it.

3. src/notify.rs (NEW) — the notifier engine + the moved I/O helpers.
   - Move these functions verbatim out of `src/hooks.rs` into here (they are no longer used by hooks): `dispatch(title,body)`, `escape_dq`, `have`, `is_executable`, `is_focused(pane)`, `focus_flags_match(flags)`. Keep the `focus_flags_match_parity` unit test (move it here too).
   - Define the engine:
     - `struct DoneEvent { pane_id: String, agent: String, loc: String }` (loc = "session:window_name").
     - `pub struct Notifier { snapshot: HashMap<String,String>, pending: Vec<DoneEvent>, window_since: Option<std::time::Instant>, window: std::time::Duration }` — `snapshot` maps pane_id → last effective status seen.
     - `pub fn new(window: Duration) -> Notifier`.
     - `pub fn seed(&mut self, rows: &[crate::collect::Row])` — set `snapshot[pane_id] = effective_status(row)` for every row, fire nothing. Called once at TUI startup so pre-existing attention/done panes don't flood.
     - `pub fn on_tick(&mut self, rows: &[crate::collect::Row], now: Instant)` — the core, in order:
         a. Read master switch `enabled = tmux::show_option("@agent_monitor_notify","on") == "on"`.
         b. Call the pure `diff` helper (below) to get panes newly entering `attention` / `done`, and to update `snapshot` for ALL current rows; also drop snapshot entries for panes no longer present.
         c. If `!enabled`: clear `pending`, set `window_since=None`, and return (snapshot already updated, so flipping the switch on later does not replay old transitions).
         d. For each newly-`attention` pane: if `is_focused(pane_id)` skip; else compose and `dispatch` ONE alert immediately. Body uses `loc = tmux::display_message(pane,"#{session_name}:#{window_name}")`, `agent = tmux::display_message(pane,"#{pane_current_command}")` (fallback "Agent"), and `message = state::load(pane).message`. Title `⚠ <agent> needs you`, body `loc` + (` — <message>` if message non-empty).
         e. For each newly-`done` pane: if `is_focused(pane_id)` skip; else capture a `DoneEvent` (agent + loc via the same display_message calls) and push to `pending`; if `window_since` is None set it to `now`.
         f. Flush check: if `window_since` is Some and `now - window_since >= window`: build ONE done summary from `pending` (via the pure `done_summary` helper), `dispatch` it, clear `pending`, set `window_since=None`.
   - Pure, unit-tested helpers (no I/O):
     - `fn diff(snapshot: &mut HashMap<String,String>, rows: &[Row]) -> Transitions` where `Transitions { attention: Vec<String>, done: Vec<String> }` (pane ids). For each row compute `eff = effective_status(&row.status,row.unseen)`; if `eff` differs from the stored snapshot value AND `eff` is `"attention"` or `"done"`, record the pane id in the matching list; then set `snapshot[pane_id]=eff`. After processing, remove snapshot keys for pane ids not in `rows`. (A pane that goes done→working→done must be reported done twice — the snapshot update makes this work.)
     - `fn attention_body(loc: &str, message: &str) -> String` — `loc` plus ` — <message>` when message is non-empty.
     - `fn done_summary(events: &[DoneEvent], width: usize) -> (String,String)` — one event → title `✓ <agent> done`, body `loc`. Many → title `✓ <n> agents done`, body = the comma-joined `loc` list fitting within `width` columns; when locations are omitted, append a ` +<k> more` marker (k = omitted count) keeping the whole body within `width`. (Pick a sane `width`, e.g. 60.)
   - Keep the implementation and its tests together in this file.

4. src/hooks.rs — strip dispatch; keep reclassify + stamp.
   - `notify(event)`: keep the `$TMUX_PANE` guard, `read_stdin_message`, `reclassify`, and the state stamp. Attention now passes the message: `state::set_attention(&pane, Some(&message))` (or `None` when empty). Then RETURN — remove the master-switch gate, focus-suppression, title/body compose, and dispatch (steps 2–4 of the old body).
   - Delete the functions moved to `notify.rs`: `is_focused`, `focus_flags_match`, `dispatch`, `escape_dq`, `have`, `is_executable`, and the `focus_flags_match_parity` test.
   - Update the module-level doc comment (remove the claim that notify fires a notification; it now only stamps).
   - `reclassify` and `read_stdin_message` stay. The settings.json installer code, focus-hook registration, and all other functions stay unchanged.

5. src/tui.rs — wire the Notifier into the always-on loop.
   - Add `use crate::notify::Notifier;` and `use std::time::Instant` (already imported).
   - Add a window-option parse next to `parse_refresh`: `fn parse_window(s:&str)->Duration` → parse seconds (fractional ok), fallback `config::NOTIFY_WINDOW_DEFAULT_SECS`. Read it in `run()` from `tmux::show_option("@agent_monitor_notify_window", "15")`.
   - `App` gains `notifier: Notifier`. `App::new(...)` takes the window Duration and builds `Notifier::new(window)`.
   - In `run()`/`App::run`: after the initial `self.refresh_data()`, call `self.notifier.seed(&self.rows)` (no alerts at startup).
   - After each `refresh_data()` driven by a tick OR the `r` key, call `self.notifier.on_tick(&self.rows, Instant::now())`. (Keep the notifier call OUT of the seed path. Simplest: a small `self.refresh_and_notify()` used by the tick and `r` branches, while startup uses `refresh_data()` + `seed`.)
   - Do not notify on pure navigation (j/k) — those don't call refresh_data.

6. src/main.rs — update only the `notify` doc comment to say it stamps state (dispatch now lives in the sidebar). No dispatch-table change (the `notify attention|done` subcommand still routes to `hooks::notify`). Add `mod notify;`.

7. Docs.
   - docs/sidebar.md — document that the sidebar is the desktop notifier: attention fires immediately (one per pane), done is coalesced into a 15s window (`@agent_monitor_notify_window`, default 15), gated by `@agent_monitor_notify`; note alerts require the sidebar running.
   - docs/claude-hooks.md — note the `notify` hook now only stamps pane state; desktop dispatch moved to the sidebar.
   - README.md — update the notifications section and add `@agent_monitor_notify_window`.
```

## Risks / side-effects

- Desktop notifications now require the sidebar to be running (accepted trade-off).
- ~1.5s tick granularity adds small latency to attention alerts and sets the done-window resolution.
- Focus-suppression for done is evaluated at detection time, not at flush — if you focus a done pane after it's captured but before the 15s flush, it may still appear in the summary (minor, accepted).
- `set_attention` signature change touches state.rs tests and the hooks.rs caller.
- `last_notify_state`/`last_notify_ts` fields in PaneState remain unused dead fields (left as-is, out of scope to remove).

**Complexity:** Medium.

## Design decisions (from the pair-programming dialog)

- The bare requirement is "notify when Claude needs action, and when Claude is done." Both already fire today; the work is about WHERE they fire from and how they're rate-limited.
- The user gets to a flagged pane via the sidebar TUI, so click-to-jump (dropped in the rewrite) is NOT being restored.
- The noise to kill is the AGGREGATE case (many panes done at once), not same-pane repeats. So per-pane 4s debounce is NOT what we want; a cross-pane coalescing window is.
- The sidebar is always running. This is the enabling fact: the TUI already polls pane state every tick and computes effective status, so it can own notification dispatch and coalesce across panes for free. Hooks stop dispatching; they only stamp state.
- Attention is urgent → fires immediately (next tick), one alert per pane, so the user knows exactly which pane. Done is the noisy one → coalesced into a single summary per 15s window.
- Window length default 15s, configurable via `@agent_monitor_notify_window`. Master switch `@agent_monitor_notify` still gates everything. No `@agent_monitor_notify_done` toggle (stays removed).
- Attention body should include the Claude permission message. The TUI doesn't receive hook stdin, so the message must be persisted: add `message` to PaneState, written by the notify hook on attention, read by the TUI when composing. set_working/set_done clear it.
- Startup must not flood: seed the snapshot from current state on the first refresh, firing nothing.
- When the master switch is off, keep the snapshot updated but fire nothing and drop any pending window, so toggling it on later doesn't replay old transitions.
- Done summary: one → "✓ <agent> done — session:window"; many → "✓ N agents done" plus the pane/location list if it fits the line.
- The focus/dispatch helpers (is_focused, focus_flags_match, dispatch cascade, have, escape_dq) move from hooks.rs to a new notify.rs so both the (now stamp-only) hook file stays lean and the engine owns them.
