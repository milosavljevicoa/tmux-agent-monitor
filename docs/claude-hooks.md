# Claude Code hooks

The dashboard reads **working** / **idle** straight from the pane title, so it works with no hooks at all. Hooks add two things:

1. **needs attention** and **done** states (authoritative, not guessable from the title).
2. Focus-aware desktop notifications.

## What gets installed

`hooks/install.sh` adds these entries to `~/.claude/settings.json` (path overridable with `$CLAUDE_CONFIG_DIR`):

| Event | Command | Effect |
| --- | --- | --- |
| `Notification` | `scripts/notify.sh attention` | mark pane as needing attention + notify |
| `PermissionRequest` | `scripts/notify.sh attention` | same, for tool-permission prompts |
| `Stop` | `scripts/notify.sh done` | mark pane done + notify |
| `UserPromptSubmit` | `scripts/state.sh working` | mark pane working, clear flags |

Each writes a tiny per-pane state file under `${XDG_STATE_HOME:-~/.local/state}/tmux-agent-monitor/`, keyed by `$TMUX_PANE`. Separately, the `agent-monitor` sidebar registers a tmux `pane-focus-in` hook at startup that clears the "unseen" badge when you focus a pane — independent of these Claude Code hooks.

## Safety

* Backs up `settings.json` to `settings.json.ccmon-backup.<timestamp>` first.
* Idempotent — re-running replaces its own entries, never duplicates.
* Validates the result with `jq empty` before swapping the file in.
* Leaves every other hook you have untouched.

`--prune-noisy` additionally strips plain "notify on every Stop" osascript/`notify-send` lines so you don't get double notifications. It does not touch anything else.

## Manual install

If you'd rather not run the script, add the four entries above by hand, using absolute paths to this plugin's `scripts/` directory. Notifications are backgrounded and each hook exits `0`, so they won't block or interfere with Claude Code.

## Remove

```bash
hooks/uninstall.sh                       # remove our entries
hooks/uninstall.sh --restore <backup>    # or restore a full backup
```
