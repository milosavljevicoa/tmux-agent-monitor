# Changelog

All notable changes to this project are documented here. Format loosely follows
[Keep a Changelog](https://keepachangelog.com/); versioning is [SemVer](https://semver.org/).

## [Unreleased]

### Added
- Multi-agent support: detects any terminal coding agent (Claude Code, Codex,
  Copilot CLI, Gemini CLI, aider, …) via the configurable `@agent_monitor_commands`
  option. Each row is tagged with which agent it is.
- `running` status for agents that are present but don't expose a working/idle
  state in their pane title.
- Popup dashboard (`prefix + a`) listing all tmux windows running an agent,
  grouped by session, with jump-to-window.
- Always-on live side pane (`scripts/agent-monitor` / `scripts/tui.sh`),
  width-aware for a narrow sidebar.
- Status detection with no setup: `working` / `idle` from an agent's pane title
  glyph (Claude Code today); `needs attention` / `done` from optional hooks.
- Focus-aware, cross-platform desktop notifications (macOS / Linux) labeled with
  the agent name, with click-to-jump on macOS.
- Opt-in, idempotent Claude Code hooks adapter (installer) with backup and
  `--prune-noisy`.
- Configurable keys, popup size, refresh interval, notification toggles, icons.

### Notes
- Renamed from `tmux-claude-monitor` to `tmux-agent-monitor`; options moved from
  `@claude_monitor_*` to `@agent_monitor_*`; launcher is now `agent-monitor`.
