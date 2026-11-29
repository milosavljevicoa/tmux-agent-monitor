# Claude Code hooks

The dashboard reads **working** / **idle** straight from the pane title, so it works with no hooks at all. Hooks add **needs attention** and **done** states (authoritative, not guessable from the title). The always-on sidebar then turns those states into desktop notifications — see below.

## What gets installed

`agent-monitor install-hooks` adds these entries to `~/.claude/settings.json` (path overridable with `$CLAUDE_CONFIG_DIR`):

| Event | Command | Effect |
| --- | --- | --- |
| `Notification` | `agent-monitor notify attention` | mark pane as needing attention |
| `PermissionRequest` | `agent-monitor notify attention` | same, for tool-permission prompts |
| `Stop` | `agent-monitor notify done` | mark pane done |
| `UserPromptSubmit` | `agent-monitor hook working` | mark pane working, clear flags |

Each command writes a tiny per-pane JSON state file under `${XDG_STATE_HOME:-~/.local/state}/tmux-agent-monitor/`, keyed by `$TMUX_PANE`. Separately, the `agent-monitor` sidebar registers a tmux `pane-focus-in` hook at startup that clears the "unseen" badge when you focus a pane — independent of these Claude Code hooks.

The commands record the binary's **absolute path** (resolved via `current_exe()`, normally `~/.cargo/bin/agent-monitor`). If you move the binary, re-run `install-hooks`.

## Notifications

The `notify attention` / `notify done` hook now **only** reclassifies and stamps the pane's state — it no longer fires a desktop notification. Desktop dispatch lives in the always-on sidebar, so **alerts fire only while the sidebar is running.**

* **Needs attention** fires immediately — one alert per pane, **suppressed when you're already focused on that pane.**
* **Done** is coalesced into a single summary per window, so many agents finishing at once collapse into one alert instead of a burst.

The only notification switch is the master `@agent_monitor_notify` (`on` / `off`, default `on`), which gates everything. Window length is tunable via `@agent_monitor_notify_window` (seconds, default `15`). The old `@agent_monitor_notify_done` option has been **removed**.

## Safety

* Backs up `settings.json` to `settings.json.ccmon-backup.<timestamp>` first.
* Idempotent — re-running replaces its own entries, never duplicates.
* Edits `settings.json` as native JSON (no `jq` required) and writes atomically.
* Leaves every other hook you have untouched.

`--prune-noisy` additionally strips plain "notify on every Stop" osascript/`notify-send` lines so you don't get double notifications. It does not touch anything else.

```bash
agent-monitor install-hooks --prune-noisy
```

## Manual install

If you'd rather not run `install-hooks`, add the four entries above by hand, using the absolute path to your installed `agent-monitor` binary (`which agent-monitor`). Each hook exits `0` even if it has nothing to do, so they won't block or interfere with Claude Code.

## Remove

```bash
agent-monitor uninstall-hooks                       # remove our entries
agent-monitor uninstall-hooks --restore <backup>    # or restore a full backup
```
