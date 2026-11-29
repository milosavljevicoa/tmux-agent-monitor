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
| `PreToolUse` (matcher `Task`) | `agent-monitor hook subagent` | record spawned subagents under the parent pane |
| `PostToolUse` (matcher `Task`) | `agent-monitor hook subagent-done` | mark a subagent finished so it stops showing |

Each command writes a tiny per-pane JSON state file under `${XDG_STATE_HOME:-~/.local/state}/tmux-agent-monitor/`, keyed by `$TMUX_PANE`. Separately, the `agent-monitor` sidebar registers a tmux `pane-focus-in` hook at startup that clears the "unseen" badge when you focus a pane — independent of these Claude Code hooks.

The commands record the binary's **absolute path** (resolved via `current_exe()`, normally `~/.cargo/bin/agent-monitor`). If you move the binary, re-run `install-hooks`.

## Notifications

The `notify attention` / `notify done` hook now **only** reclassifies and stamps the pane's state — it no longer fires a desktop notification. Desktop dispatch lives in the always-on sidebar, so **alerts fire only while the sidebar is running.**

* **Needs attention** fires immediately — one alert per pane, **suppressed when you're already focused on that pane.**
* **Done** is coalesced into a single summary per window, so many agents finishing at once collapse into one alert instead of a burst.

The only notification switch is the master `@agent_monitor_notify` (`on` / `off`, default `on`), which gates everything. Window length is tunable via `@agent_monitor_notify_window` (seconds, default `15`). The old `@agent_monitor_notify_done` option has been **removed**.

## Subagent monitoring

When a top-level agent spawns a subagent through Claude Code's `Task` tool, the `PreToolUse`/`Task` hook appends a `start` line — keyed by the Task's `tool_use_id` — to a per-pane `pane-<id>.subagents` append-log under the state directory, keyed by `$TMUX_PANE`. When the Task returns, the `PostToolUse`/`Task` hook appends a matching `done` line with the same `tool_use_id`. The sidebar reader subtracts the completed entries from the started ones, so only **running** subagents show.

A subagent has **one visible state only** — running. When it finishes it simply disappears; there is no "done" badge for subagents.

Backgrounded Tasks (`run_in_background: true`) are **hidden**: no `start` is recorded for them, so they never appear.

As a safety net for any completion that was never delivered (for example, the agent was interrupted mid-subagent), the whole list is also cleared at the parent's next turn — the `UserPromptSubmit` → `hook working` path clears the pane's `.subagents` log.

**Limitation — flat nesting.** Claude Code hooks give no reliable parent-pane mapping, and `$TMUX_PANE` always points to the top-level pane, so nested subagents appear **flat** under the top-level agent rather than under their immediate parent.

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

If you'd rather not run `install-hooks`, add the entries above by hand, using the absolute path to your installed `agent-monitor` binary (`which agent-monitor`). Each hook exits `0` even if it has nothing to do, so they won't block or interfere with Claude Code.

## Remove

```bash
agent-monitor uninstall-hooks                       # remove our entries
agent-monitor uninstall-hooks --restore <backup>    # or restore a full backup
```
