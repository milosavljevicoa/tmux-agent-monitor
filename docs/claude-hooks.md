# Claude Code hooks

The dashboard reads **working** / **idle** straight from the pane title, so it works with no hooks at all. Hooks add two things:

1. **needs attention** and **done** states (authoritative, not guessable from the title).
2. Desktop notifications (currently minimal — see below).

## What gets installed

`agent-monitor install-hooks` adds these entries to `~/.claude/settings.json` (path overridable with `$CLAUDE_CONFIG_DIR`):

| Event | Command | Effect |
| --- | --- | --- |
| `Notification` | `agent-monitor notify attention` | mark pane as needing attention + notify |
| `PermissionRequest` | `agent-monitor notify attention` | same, for tool-permission prompts |
| `Stop` | `agent-monitor notify done` | mark pane done + notify |
| `UserPromptSubmit` | `agent-monitor hook working` | mark pane working, clear flags |

Each command writes a tiny per-pane JSON state file under `${XDG_STATE_HOME:-~/.local/state}/tmux-agent-monitor/`, keyed by `$TMUX_PANE`. Separately, the `agent-monitor` sidebar registers a tmux `pane-focus-in` hook at startup that clears the "unseen" badge when you focus a pane — independent of these Claude Code hooks.

The commands record the binary's **absolute path** (resolved via `current_exe()`, normally `~/.cargo/bin/agent-monitor`). If you move the binary, re-run `install-hooks`.

## Notifications are minimal (Level 1)

On **needs attention** / **done** you get **one** desktop notification, **suppressed when you're already focused on that pane** (focus-suppression is kept). There is **no** debounce and **no** click-to-jump. This is a temporary downgrade from the old bash behavior and will be redesigned later.

The only notification switch is the master `@agent_monitor_notify` (`on` / `off`). The old `@agent_monitor_notify_done` option has been **removed**.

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
