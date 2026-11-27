# tmux-agent-monitor

A tmux dashboard for everyone running multiple terminal **coding agents** — [Claude Code](https://claude.com/claude-code), [Codex](https://developers.openai.com/codex/cli/), [Copilot CLI](https://github.com/github/copilot-cli), Gemini CLI, aider, and more — across tmux sessions at once. It finds every window running an agent, shows whether each is **working**, **idle**, **needs attention**, **done**, or just **running**, lets you jump straight to any of them, and notifies you (focus-aware) when one needs you — without hunting through sessions and windows.

```
  Agents  (4 active)
  ─────────────────────────────────────────────
  bolt-dp
    w3  · idle             claude  Create a skill specification template
  ▶ w4  ⚠ needs attention  claude  Refactor the billing module
  config
    w1  ● running          codex   Port the auth middleware
  4
    w3  ✓ done             claude  Capture high level concept

  j/k move · enter jump · r refresh · q quit
```

## Why

If you run several coding agents in parallel across tmux sessions, there's no single place to see which one is stuck on a permission prompt, which finished, and which is still grinding. This plugin is that place.

## How it detects status (no setup required)

* **Which windows run an agent** — panes whose `pane_current_command` is in the configured agent list (`claude`, `codex`, `copilot`, `gemini`, `aider`, … — see `@agent_monitor_commands`). Nothing else to configure.
* **working vs idle** — read live from the pane title glyph the agent sets (Claude Code uses a braille spinner = working, `✳` = idle). Agents that don't expose a state in their title simply show as **running**.
* **needs attention / done** — optional agent hooks (see below; currently a Claude Code adapter) stamp authoritative state and drive notifications. Everything else works without hooks.

Only sessions that actually have an agent pane are shown, and only the windows running one. Each row is tagged with which agent it is.

## Install

### With [TPM](https://github.com/tmux-plugins/tpm) (recommended)

```tmux
# ~/.tmux.conf  (or ~/.config/tmux/tmux.conf)
set -g @plugin 'milosavljevicoa/tmux-agent-monitor'
run '~/.tmux/plugins/tpm/tpm'   # keep this last
```

Then press <kbd>prefix</kbd> + <kbd>I</kbd> to install. Pin a release with `...tmux-agent-monitor#v1.0.0`.

### Without TPM

```bash
git clone https://github.com/milosavljevicoa/tmux-agent-monitor ~/.tmux/plugins/tmux-agent-monitor
```
```tmux
# in tmux.conf
run-shell '~/.tmux/plugins/tmux-agent-monitor/agent-monitor.tmux'
```

## Usage

### Popup (on demand)

Press <kbd>prefix</kbd> + <kbd>a</kbd> anywhere. A picker overlays the current session; move with ↑/↓ (or type to filter), press <kbd>Enter</kbd> to jump to that window and close the popup.

### Always-on sidebar (recommended)

Run the monitor in a narrow split **beside** your tmux pane — in a separate terminal split **outside** tmux (e.g. a Ghostty split). It stays visible through every tmux window/session switch, and <kbd>Enter</kbd> switches your **main** tmux client to the selected window while the sidebar stays put.

```bash
agent-monitor      # installed on your PATH; or run scripts/tui.sh directly
```

Why outside tmux: a single tmux client can't pin one pane while the area around it switches windows (and tmux blocks a pane from re-attaching the same server). A separate split drives tmux from the outside, so nothing can hide it. The TUI auto-adapts to narrow widths.

<kbd>j</kbd>/<kbd>k</kbd> or ↑/↓ move · <kbd>Enter</kbd> jump · <kbd>r</kbd> refresh · <kbd>q</kbd> quit.

See [docs/sidebar.md](docs/sidebar.md) for Ghostty/iTerm/kitty split keybinds and auto-start.

## Notifications (opt-in)

Status detection needs nothing, but desktop notifications for **needs attention** and **done** require Claude Code hooks. This is a separate, explicit step because it edits `~/.claude/settings.json`:

```bash
~/.tmux/plugins/tmux-agent-monitor/hooks/install.sh
# add --prune-noisy if you already have a "notify on every Stop" hook and
# want this plugin's focus-aware one to be the only notifier:
~/.tmux/plugins/tmux-agent-monitor/hooks/install.sh --prune-noisy
```

It backs up `settings.json`, is idempotent, and leaves your other hooks intact. Notifications are **suppressed when you're already looking at that pane**, labeled with `session:window`, and (on macOS with `terminal-notifier`) jump to the pane when clicked. Remove them with `hooks/uninstall.sh`. See [docs/claude-hooks.md](docs/claude-hooks.md).

## Options

Set before the `run '.../tpm'` line.

| Option | Default | Description |
| --- | --- | --- |
| `@agent_monitor_commands` | `claude codex copilot gemini aider cursor-agent opencode amp goose qwen crush` | Space-separated `pane_current_command` names to treat as agents |
| `@agent_monitor_key` | `a` | Prefix key that opens the popup |
| `@agent_monitor_popup_width` | `70%` | Popup width |
| `@agent_monitor_popup_height` | `60%` | Popup height |
| `@agent_monitor_refresh` | `1.5` | Side-pane refresh interval (seconds) |
| `@agent_monitor_notify` | `on` | Master switch for notifications |
| `@agent_monitor_notify_done` | `on` | Notify on "done" (set `off` for attention-only) |
| `@agent_monitor_icons` | `unicode` | `unicode` or `ascii` status icons |

```tmux
set -g @agent_monitor_key 'C'
set -g @agent_monitor_commands 'claude codex aider'   # only these
set -g @agent_monitor_notify_done 'off'
```

> **Detecting more agents:** matching is by process name, so an agent only shows up if it runs as a distinctly-named binary (e.g. `claude`, `codex`). Agents that run as `node` or `python` can't be matched by name without catching every unrelated node/python process, so they're left out of the default — add their real command name if it is distinct.

## Requirements

* **tmux ≥ 3.2** (for `display-popup`; the side pane works on older)
* **fzf** — for the popup picker (falls back to the TUI if absent)
* **jq** — only for the hooks installer
* A notifier: `terminal-notifier` or `osascript` (macOS), or `notify-send` (Linux). Falls back to a tmux message.

No Perl/Python required — title parsing is pure shell. Tested on macOS and Linux.

## Uninstall

Remove the `@plugin` line (and run `prefix` + <kbd>alt</kbd> + <kbd>u</kbd> via TPM), then `hooks/uninstall.sh` if you installed the hooks.

## License

MIT — see [LICENSE](LICENSE).
