---
status: done
completed: 2026-11-29
scope: notify-rework
spec: 03-docs
---

# Spec 03 — Document the sidebar notifier and the new window option

## Goal

Update the three docs to reflect that the always-on sidebar is now the desktop notifier (attention immediate, done coalesced into a configurable window), the `notify` hook only stamps state, and `@agent_monitor_notify_window` exists.

## Context

Behavior being documented (implemented in specs 01–02):

- The sidebar TUI is the sole desktop notifier. Alerts fire only while the sidebar is running.
- **Attention** fires immediately (one alert per newly-attention pane), suppressed when that pane is focused.
- **Done** is coalesced into a single summary per window; many-at-once collapses to `✓ N agents done` (+ the location list if it fits).
- Window length is configurable via the tmux option `@agent_monitor_notify_window` (seconds, fractional ok, **default 15**).
- The master switch `@agent_monitor_notify` (`on`/`off`, default `on`) still gates everything; `@agent_monitor_notify_done` stays removed.
- The `notify attention|done` Claude hook now **only** reclassifies and stamps pane state — it no longer dispatches a desktop notification.

### Files and current anchors

- `docs/sidebar.md` — options list at `docs/sidebar.md:52-53` (add the notifier section + `@agent_monitor_notify_window` here).
- `docs/claude-hooks.md` — the hook table (`:14-16`), the "one desktop notification / focus-suppressed / temporary downgrade" paragraph (`:25`), and the master-switch note (`:27`).
- `README.md` — the Notifications section (`README.md:72-93`), the options table (`:106`), and the removed-option note (`:114-115`).

## Out of scope

- Any code change (specs 01–02). This spec is docs only.
- Describing internal engine types (`Notifier`, `diff`, `DoneEvent`) — user-facing docs describe behavior, not implementation.

## Steps

### 1. `docs/sidebar.md`

- Add a short "Desktop notifications" subsection stating the sidebar is the notifier: attention fires immediately (one per pane, focus-suppressed); done is coalesced into a single summary per window; alerts require the sidebar to be running.
- Add to the options list: `@agent_monitor_notify_window` — done-coalesce window in seconds (default `15`), and `@agent_monitor_notify` — master switch (`on`/`off`, default `on`).

### 2. `docs/claude-hooks.md`

- Update the hook table so the `Notification` / `PermissionRequest` / `Stop` rows describe the action as "mark pane as needing attention / done" only (drop "+ notify").
- Replace the "one desktop notification … temporary downgrade" paragraph (`:25`): the `notify` hook now only stamps pane state; desktop dispatch moved to the always-on sidebar. Attention fires immediately (one per pane, focus-suppressed); done is coalesced into a window summary. Note alerts require the sidebar running.
- Keep the master-switch note; it is unchanged. `@agent_monitor_notify_done` stays removed.

### 3. `README.md`

- Update the Notifications section (`:72-93`): dispatch happens from the sidebar, not the hooks; hooks stamp state. Describe attention-immediate / done-coalesced behavior and the "sidebar must be running" caveat. Replace the "Level 1 / minimal / temporary" callout accordingly.
- Add `@agent_monitor_notify_window` to the options table (`:106`) with default `15` and a one-line description.
- Keep the `@agent_monitor_notify_done` removed note.

## Acceptance criteria

- All three docs describe the sidebar as the notifier and state that alerts require it running.
- `@agent_monitor_notify_window` (default 15) is documented in both `docs/sidebar.md` and the `README.md` options table.
- No doc still claims the `notify` hook fires a desktop notification, or describes notifications as a "temporary / Level 1 downgrade."
- `@agent_monitor_notify` (master switch) remains documented; `@agent_monitor_notify_done` remains noted as removed.
- No code or test files are modified by this spec.

## Dependencies

None for writing. The documented behavior ships with specs 01–02, so land this alongside or after them.
