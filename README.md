# tmux-agent-monitor

A tmux dashboard for everyone running multiple terminal **coding agents** — [Claude Code](https://claude.com/claude-code), [Codex](https://developers.openai.com/codex/cli/), [Copilot CLI](https://github.com/github/copilot-cli), Gemini CLI, aider, and more — across tmux sessions at once. It finds every window running an agent, shows whether each is **working**, **idle**, **needs attention**, **done**, or just **running**, lets you jump straight to any of them, and notifies you (focus-aware) when one needs you — without hunting through sessions and windows.

```
  Agents  (4 active)
  ─────────────────────────────────────────────
  project
    w3  · idle             claude  Create a skill specification template
  ▶ w4  ⚠ needs attention  claude  Refactor the billing module
  config
    w1  ● running          codex   Port the auth middleware
  4
    w3  ✓ done             claude  Capture high level concept

  j/k move · enter jump · r refresh · q quit
```

The whole tool is a single self-contained Rust binary, `agent-monitor`.

## Why

If you run several coding agents in parallel across tmux sessions, there's no single place to see which one is stuck on a permission prompt, which finished, and which is still grinding. This tool is that place.

## How it detects status (no setup required)

* **Which windows run an agent** — panes whose foreground process (argv[0] of the tty's job leader, via `ps`; tmux's `pane_current_command` as a fallback) is in the configured agent list (`claude`, `codex`, `copilot`, `gemini`, `aider`, … — see `@agent_monitor_commands`). Nothing else to configure.
* **working vs idle** — read live from the pane title glyph the agent sets (Claude Code uses a braille spinner = working, `✳` = idle). Agents that don't expose a state in their title simply show as **running**.
* **needs attention / done** — optional agent hooks (see below; currently a Claude Code adapter) stamp authoritative state and drive notifications. Everything else works without hooks.

Only sessions that actually have an agent pane are shown, and only the windows running one. Each row is tagged with which agent it is.

## Install

Build and install the binary with Cargo (needs a [Rust toolchain](https://rustup.rs/)):

```bash
git clone https://github.com/milosavljevicoa/tmux-agent-monitor
cd tmux-agent-monitor
cargo install --path .
```

This installs `agent-monitor` into `~/.cargo/bin`, which `rustup` already puts on your `PATH`. To upgrade after pulling new changes, reinstall over the old binary:

```bash
cargo install --path . --force
```

That's the whole install — no `~/.tmux.conf` changes required. Desktop notifications are a separate opt-in step (see below).

## Usage

```bash
agent-monitor                 # launch the always-on sidebar (TUI)
agent-monitor collect         # print one TSV row per agent pane
agent-monitor install-hooks   # opt in to Claude Code notifications (see below)
agent-monitor uninstall-hooks # remove them
```

### Always-on sidebar

Run `agent-monitor` with no arguments in a narrow split **beside** your tmux pane — in a separate terminal split **outside** tmux (e.g. a Ghostty split). It stays visible through every tmux window/session switch, and <kbd>Enter</kbd> switches your **main** tmux client to the selected window while the sidebar stays put.

Why outside tmux: a single tmux client can't pin one pane while the area around it switches windows (and tmux blocks a pane from re-attaching the same server). A separate split drives tmux from the outside, so nothing can hide it. The TUI auto-adapts to narrow widths.

On launch it also registers a tmux `pane-focus-in` hook so that focusing an agent pane **directly inside tmux** clears its "unseen"/done badge (jumping from the sidebar already does). The hook is appended without clobbering your own, rides on the running tmux server, and re-applies every launch — so it needs no config line and survives tmux restarts.

<kbd>j</kbd>/<kbd>k</kbd> or ↑/↓ move · <kbd>Enter</kbd> jump · <kbd>r</kbd> refresh · <kbd>q</kbd> quit.

See [docs/sidebar.md](docs/sidebar.md) for Ghostty/iTerm/kitty split keybinds and auto-start.

## Notifications (opt-in)

Status detection needs nothing, but desktop notifications for **needs attention** and **done** require Claude Code hooks. The hooks only stamp authoritative pane state; the **always-on sidebar does the dispatch**, so **alerts fire only while the sidebar is running.** Installing the hooks is a separate, explicit step because it edits `${CLAUDE_CONFIG_DIR:-~/.claude}/settings.json`:

```bash
agent-monitor install-hooks
# add --prune-noisy if you already have a "notify on every Stop" hook and want
# this tool's focus-aware one to be the only notifier:
agent-monitor install-hooks --prune-noisy
```

`install-hooks` backs up `settings.json` first (to `settings.json.ccmon-backup.<timestamp>`), is idempotent, leaves your other hooks intact, and records the binary's **absolute path** (`~/.cargo/bin/agent-monitor`). If you move the binary, re-run `install-hooks`. It writes native JSON — no `jq` required. Remove the entries with:

```bash
agent-monitor uninstall-hooks                     # remove our entries
agent-monitor uninstall-hooks --restore <backup>  # or restore a full backup
```

See [docs/claude-hooks.md](docs/claude-hooks.md).

> **Dispatch happens from the sidebar, so alerts fire only while it's running.**
> **Needs attention** fires immediately — one alert per pane, **suppressed when
> you're already focused on that pane.** **Done** is coalesced into a single
> summary per window, so many agents finishing at once collapse into one
> `✓ N agents done` alert instead of a burst. Tune the window with
> `@agent_monitor_notify_window` (default `15` seconds).

## Options

These are read as tmux options, so set them in your `~/.tmux.conf` (they're optional — the defaults work out of the box):

| Option | Default | Description |
| --- | --- | --- |
| `@agent_monitor_commands` | `claude codex copilot gemini aider cursor-agent opencode amp goose qwen crush` | Space-separated process names to treat as agents |
| `@agent_monitor_refresh` | `1.5` | Side-pane refresh interval (seconds) |
| `@agent_monitor_notify` | `on` | Master switch for notifications (`on` / `off`) |
| `@agent_monitor_notify_window` | `15` | Done-coalesce window in seconds (fractional allowed) |
| `@agent_monitor_icons` | `unicode` | `unicode` or `ascii` status icons |

```tmux
set -g @agent_monitor_commands 'claude codex aider'   # only these
set -g @agent_monitor_notify 'off'                    # silence notifications
```

> `@agent_monitor_notify_done` has been **removed**. The only notification switch
> is now the master `@agent_monitor_notify` (on|off).

The following environment variables are also honored:

| Variable | Default | Description |
| --- | --- | --- |
| `CM_STATE_DIR` | `${XDG_STATE_HOME:-~/.local/state}/tmux-agent-monitor` | Where per-pane state files live |
| `CM_ATTENTION_TTL` | `21600` | Seconds a `needs attention` stamp stays fresh |
| `CM_AGENTS_DEFAULT` | built-in list | Override the default agent command list |
| `CLAUDE_CONFIG_DIR` | `~/.claude` | Directory holding `settings.json` for `install-hooks` |

> **Detecting more agents:** matching is by process name, so an agent only shows up if it runs as a distinctly-named binary (e.g. `claude`, `codex`). Agents that run as `node` or `python` can't be matched by name without catching every unrelated node/python process, so they're left out of the default — add their real command name if it is distinct.

## Requirements

* **tmux** — any reasonably recent version; the side pane drives it from outside
* A **Rust toolchain** to build/install (`cargo install --path .`)
* A notifier: `terminal-notifier` or `osascript` (macOS), or `notify-send` (Linux). Falls back to a tmux message.

No `jq` required — `settings.json` editing is now native. Tested on macOS and Linux.

## Uninstall

```bash
agent-monitor uninstall-hooks   # if you installed the Claude Code hooks
cargo uninstall agent-monitor   # remove the binary
```

The `pane-focus-in` hook is runtime-only — it clears itself the next time your tmux server restarts (or run `tmux set-hook -gpu pane-focus-in` to drop it immediately; note that also removes any of your own pane-focus-in hooks).

## License

MIT — see [LICENSE](LICENSE).
