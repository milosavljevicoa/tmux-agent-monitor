# Always-on sidebar

Run `agent-monitor` in a narrow terminal split that sits
**outside** tmux. It stays visible while you move around tmux, and <kbd>Enter</kbd>
switches your main tmux client to the selected window.

> Your login shell must **not** auto-attach tmux for the split to be "outside"
> tmux. If yours does, start the split with `env -u TMUX agent-monitor` won't
> help (the shell is already attached) — instead launch it from a terminal
> profile/command that doesn't attach.

When a top-level agent spawns subagents, the ones currently running appear as
indented, non-selectable bullets (`• <type> — <description>`) under that agent's
row. Each bullet disappears when its subagent finishes, and the whole list is
cleared on the agent's next turn. Bullets are decoration only: <kbd>j</kbd>/<kbd>k</kbd>
move between agent rows, and <kbd>Enter</kbd> still jumps to the parent pane.

## Ghostty

Default macOS split shortcuts: <kbd>⌘</kbd><kbd>D</kbd> (split right),
<kbd>⌘</kbd><kbd>⇧</kbd><kbd>D</kbd> (split down). Open a split, then run
`agent-monitor` (or the `ccmon` alias). Resize it narrow with
<kbd>⌘</kbd><kbd>⌥</kbd><kbd>←/→</kbd>.

Optional explicit keybinds in `~/.config/ghostty/config`:

```ini
# open a split for the monitor (then type `agent-monitor`)
keybind = cmd+shift+m=new_split:right
# move focus between splits
keybind = cmd+alt+left=goto_split:left
keybind = cmd+alt+right=goto_split:right
```

Ghostty can't auto-run a command in a keybind-created split, so type
`agent-monitor` once after splitting (press ↑ to recall it next time).

### Auto-start as a dedicated monitor window

Ghostty supports `-e`, so you can launch a standalone monitor window and place
it as a sidebar — handy for a macOS Login Item or a shell startup line:

```bash
ghostty -e agent-monitor
```

## iTerm2 / kitty / WezTerm

* **iTerm2** — <kbd>⌘</kbd><kbd>D</kbd> split, run `agent-monitor`. For
  auto-start, make a dedicated Profile with "Send text at start":
  `agent-monitor\n`.
* **kitty** — `kitten @ launch --location=vsplit agent-monitor`, or a startup
  session file with `launch agent-monitor`.
* **WezTerm** — `wezterm cli split-pane --right -- agent-monitor`.

## Desktop notifications

The always-on sidebar is the desktop notifier. Because dispatch happens here,
**alerts fire only while the sidebar is running.**

* **Needs attention** fires immediately — one alert per pane as it enters the
  state, **suppressed when you're already focused on that pane.**
* **Done** is coalesced into a single summary per window, so many agents
  finishing at once collapse into one alert (`✓ N agents done` plus the
  locations that fit) instead of a burst.

## Tuning

* `@agent_monitor_refresh` — refresh seconds (default `1.5`).
* `@agent_monitor_notify` — master switch for notifications, `on` / `off`
  (default `on`). Gates everything above.
* `@agent_monitor_notify_window` — done-coalesce window in seconds, fractional
  allowed (default `15`).
* `@agent_monitor_icons` — `unicode` (default) or `ascii`.
* The TUI switches to a compact one-icon-per-row layout below ~52 columns, so a
  narrow sidebar looks right automatically.
