#!/usr/bin/env bash
# tmux-agent-monitor — helpers (option reading; no external interpreter deps)

# get_tmux_option <@option> <default>
get_tmux_option() {
  local opt="$1" def="$2" val=""
  if command -v tmux >/dev/null 2>&1; then
    val="$(tmux show-option -gqv "$opt" 2>/dev/null)"
  fi
  if [ -n "$val" ]; then printf '%s' "$val"; else printf '%s' "$def"; fi
}
