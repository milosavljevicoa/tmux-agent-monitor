# Changelog

All notable changes to this project are documented here. Format loosely follows
[Keep a Changelog](https://keepachangelog.com/); versioning is [SemVer](https://semver.org/).

## [Unreleased]

### Changed
- No longer a tmux plugin. Dropped the `agent-monitor.tmux` TPM entry point;
  install is now just putting `agent-monitor` on your `PATH`. The `pane-focus-in`
  hook that clears a pane's "unseen" badge is now registered by the sidebar at
  startup (idempotent, appends without clobbering your own hook, survives tmux
  server restarts), so no `~/.tmux.conf` line is required.

### Fixed
- A finished pane no longer flips from `done` to `needs attention`. Claude Code's
  `Notification` hook fires the idle "waiting for your input" message ~60s after a
  turn ends; `notify.sh` now re-classifies that message as `done` instead of
  `attention`. Genuine permission prompts (via `PermissionRequest` and other
  `Notification` messages) still surface as `needs attention`.

### Added
- Multi-agent support: detects any terminal coding agent (Claude Code, Codex,
  Copilot CLI, Gemini CLI, aider, …) via the configurable `@agent_monitor_commands`
  option. Each row is tagged with which agent it is.
- `running` status for agents that are present but don't expose a working/idle
  state in their pane title.
- Always-on live side pane (`agent-monitor` / `scripts/tui.sh`), grouped by
  session with jump-to-window, width-aware for a narrow sidebar.
- Status detection with no setup: `working` / `idle` from an agent's pane title
  glyph (Claude Code today); `needs attention` / `done` from optional hooks.
- Focus-aware, cross-platform desktop notifications (macOS / Linux) labeled with
  the agent name, with click-to-jump on macOS.
- Opt-in, idempotent Claude Code hooks adapter (installer) with backup and
  `--prune-noisy`.
- Configurable agent list, refresh interval, notification toggles, icons.

### Notes
- Renamed from `tmux-claude-monitor` to `tmux-agent-monitor`; options moved from
  `@claude_monitor_*` to `@agent_monitor_*`; launcher is now `agent-monitor`.
