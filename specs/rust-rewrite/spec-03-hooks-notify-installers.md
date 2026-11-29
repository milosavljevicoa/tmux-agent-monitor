---
status: done
completed: 2026-11-29
---

# Spec 03 — Write/integration path: hooks, minimal notify, focus hook, settings.json installers

## Goal
Implement `src/hooks.rs`: the Claude Code hook subcommands (`hook working`, `hook seen`, `notify attention|done`) that stamp per-pane state and fire a minimal notification, plus the tmux focus-hook registration and the `install-hooks`/`uninstall-hooks` subcommands that edit `~/.claude/settings.json`.

## Context

This is the write/integration half: short-lived processes invoked by Claude Code hooks and the tmux pane-focus-in hook. Read these bash files for exact parity:
- `scripts/state.sh` — `working` / `seen` stamping.
- `scripts/notify.sh` — the reclassify, state stamping, notification gating and dispatch cascade. NOTE: the Level-1 rewrite DROPS the 4s debounce and macOS click-to-jump (`-execute`) from this file. Keep: reclassify, state stamp, master-switch gate, **focus-suppression**, one-shot dispatch.
- `scripts/lib.sh` → `cm_install_focus_hook` — the focus-hook registration.
- `hooks/install.sh` and `hooks/uninstall.sh` — the settings.json edit logic (reimplement with `serde_json`, no `jq`).

### Depends on spec 01 contracts
- `state::set_working`, `state::set_seen`, `state::set_attention`, `state::set_done`, `state::now`.
- `tmux::show_option`, `tmux::display_message`, `tmux::set_hook`, `tmux::show_hooks`.
- `CLAUDE_CONFIG_DIR` handling / config constants from spec 01.
- The binary's own absolute path via `std::env::current_exe()` — written into both the tmux focus hook and the settings.json commands.

### Hook stamping (parity with state.sh / notify.sh)
- `hook working` — read `$TMUX_PANE` env; if empty, exit 0. Stamp `state=working, unseen=0, ts=now` (`state::set_working`).
- `hook seen <pane_id>` — stamp `unseen=0` for the given pane (`state::set_seen`). (`$TMUX_PANE` not used here; the pane id is the argument, passed by the tmux focus hook.)
- `notify <attention|done>` — read `$TMUX_PANE` (exit 0 if empty), read Claude hook JSON from stdin (best-effort), extract `.message` with `serde_json`.

### KEEP: "waiting for your input" reclassify (state correctness, not noise)
In `notify`, BEFORE stamping: if `event == attention` AND the extracted `.message` contains the substring `waiting for your input`, change `event` to `done`. Rationale: Claude's Notification hook fires both for real permission prompts (true attention) and the idle "waiting for your input" message ~60s after a turn ends; without this, a finished `done` pane flips back to `needs attention`. This stays even at Level 1.

### State stamp then minimal notify
After reclassify:
- `attention` → `state::set_attention` (state=attention, unseen=1, ts=now).
- `done` → `state::set_done` (state=idle, unseen=1, ts=now).
- any other event → exit 0.

Then the minimal (Level 1) notification:
- Gate on the master switch: if `tmux::show_option("@agent_monitor_notify", "on") != "on"` → exit 0. There is NO `@agent_monitor_notify_done` anymore (removed) and NO per-event granularity.
- KEEP focus-suppression: if the pane is currently focused → exit 0 (do not notify a pane you're already looking at). Parity with `cm_is_focused`: read `tmux::display_message(pane, "#{pane_active}#{window_active}#{session_attached}")` and treat it as focused when it matches `11[1-9]*` (active pane, active window, at least one session attached). Non-fatal: if the display-message call fails/returns empty, treat as not focused and continue.
- NO debounce, NO click-to-jump. `last_notify_state`/`last_notify_ts` are not read or written.
- Fire exactly ONE desktop notification via this shell-out cascade (first available wins):
  1. `terminal-notifier -title <t> -message <b>` (macOS, best). (Drop `-sound`/`-execute`? Keep it minimal — a plain title+message is sufficient; a `-sound Glass` is optional and harmless, but do NOT pass `-execute`.)
  2. else `osascript -e 'display notification "<b>" with title "<t>"'` (macOS). Escape embedded quotes in `t`/`b`.
  3. else `notify-send <t> <b>` (Linux).
  4. else `tmux display-message "<t>: <b>"`.
- Compose title/body from the pane like notify.sh did: `loc = display_message(pane, "#{session_name}:#{window_name}")`, `agent = display_message(pane, "#{pane_current_command}")`, label = agent or "Agent". `attention` → title `⚠ <label> needs you`, body `loc` (+ ` — <message>` if present); `done` → title `✓ <label> done`, body `loc`.
- Exit 0 fast; the notification may be fire-and-forget but must not block Claude. (The bash backgrounded it; a short synchronous shell-out that returns quickly is acceptable since these are minimal.)

### Focus hook registration (parity with cm_install_focus_hook)
`fn install_focus_hook()` — called by the TUI at startup (spec 02 calls it):
- If no tmux server / tmux unavailable → return quietly (non-fatal).
- Dedup: if `tmux::show_hooks()` (`show-hooks -gp`) output already contains the marker `tmux-agent-monitor` → do nothing.
- Else append (`set-hook -gpa pane-focus-in`) a hook whose command is:
  `run-shell -b "<exe> hook seen '#{pane_id}' # tmux-agent-monitor"`
  where `<exe>` is `current_exe()` absolute path. `-gpa`: global, pane-scoped, append — never clobber the user's own hook. The trailing `# tmux-agent-monitor` comment is the dedup marker.

### settings.json installer (parity with hooks/install.sh, using serde_json — no jq)
`fn install_hooks(prune_noisy: bool)`:
- Path: `${CLAUDE_CONFIG_DIR:-$HOME/.claude}/settings.json`. If missing, create `{}`.
- Back up to `settings.json.ccmon-backup.<timestamp>` before writing.
- Parse with `serde_json::Value`, preserving all unrelated keys/hooks.
- Marker: embed `tmux-agent-monitor` in every command string we add (append ` # tmux-agent-monitor`). This marker is what the idempotent clean + uninstall match on. (The exe path may also contain `agent-monitor`, but the explicit marker is the stable contract.)
- Idempotency: for each of the four hook events, first REMOVE any existing entry whose command contains `tmux-agent-monitor`, then add our fresh entry. Drop any hook groups that become empty.
- Entries added (each the standard Claude hook shape `{"hooks":[{"type":"command","command":"<cmd>"}]}`), `<exe>` = `current_exe()`:
  - `Stop` → `<exe> notify done # tmux-agent-monitor`
  - `Notification` → `<exe> notify attention # tmux-agent-monitor`
  - `PermissionRequest` → `<exe> notify attention # tmux-agent-monitor`
  - `UserPromptSubmit` → `<exe> hook working # tmux-agent-monitor`
- `--prune-noisy`: additionally strip plain built-in notifier lines — `Stop` entries whose command contains `display notification "Done"` or `notify-send`; `Notification` entries whose command contains `display notification` or `notify-send`. (Do this before adding ours, matching install.sh order.)
- Validate the resulting JSON (serialize cleanly) then write atomically (temp file + rename).

`fn uninstall_hooks()` (parity with hooks/uninstall.sh):
- Remove only entries whose command contains the `tmux-agent-monitor` marker, across all hook events; drop now-empty hook groups; leave everything else intact.
- Support `--restore <backup-file>`: copy the given backup over `settings.json` (error if the backup file is missing).

## Out of scope
- `collect.rs` / `tui.rs` (spec 02) — but this spec OWNS `install_focus_hook`, which spec 02 calls.
- `main.rs` dispatch (spec 04) — but expose the public functions (`run_working`, `seen`, `notify`, `install_focus_hook`, `install_hooks`, `uninstall_hooks`) so spec 04 can wire the subcommands.
- README/docs/CHANGELOG and deleting bash (spec 04).

## Steps
1. Write `src/hooks.rs` with: `hook working` / `hook seen` stamping; `notify` with the reclassify → stamp → minimal dispatch cascade gated on `@agent_monitor_notify`; `install_focus_hook`; `install_hooks(prune_noisy)`; `uninstall_hooks()` (+ `--restore`).
2. Use `current_exe()` for all embedded command paths.
3. Add unit tests for the pure/file-level logic (see acceptance).
4. Ensure `cargo build` and `cargo test` pass.

## Acceptance criteria
- `cargo build` succeeds; `cargo test` passes.
- Unit tests cover:
  - The "waiting for your input" reclassify: a function taking `(event, message)` → effective event returns `done` when event is `attention` and message contains the phrase, and leaves other cases unchanged.
  - settings.json install is idempotent: running install twice on a `serde_json::Value` yields exactly one copy of each of the four entries.
  - install preserves an unrelated pre-existing hook (e.g. a user's own `Stop` entry with no marker survives).
  - `--prune-noisy` removes a plain notifier line (a `Stop` entry whose command contains `display notification "Done"` or `notify-send`).
  - uninstall removes only marked entries and leaves an unrelated hook intact; empty groups are dropped.
  - (Drive these tests off an in-memory `serde_json::Value` or a temp file via `CLAUDE_CONFIG_DIR` so the real settings are never touched.)
- `install_focus_hook`, the stamping commands, and the live notify dispatch are thin tmux/shell wrappers — manual verification only, not unit tested.

## Dependencies
- Spec 01 (core domain) must merge first.
- Independent of spec 02's internals, but spec 02's TUI calls `install_focus_hook` from this spec — coordinate merge order (prefer 03 before 02, or stub in 02).
