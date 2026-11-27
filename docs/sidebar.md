# Always-on sidebar

Run `agent-monitor` (or `scripts/tui.sh`) in a narrow terminal split that sits
**outside** tmux. It stays visible while you move around tmux, and <kbd>Enter</kbd>
switches your main tmux client to the selected window.

> Your login shell must **not** auto-attach tmux for the split to be "outside"
> tmux. If yours does, start the split with `env -u TMUX agent-monitor` won't
> help (the shell is already attached) — instead launch it from a terminal
> profile/command that doesn't attach, or use the tmux popup (`prefix + a`).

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

## Tuning

* `@agent_monitor_refresh` — refresh seconds (default `1.5`).
* `@agent_monitor_icons` — `unicode` (default) or `ascii`.
* The TUI switches to a compact one-icon-per-row layout below ~52 columns, so a
  narrow sidebar looks right automatically.
