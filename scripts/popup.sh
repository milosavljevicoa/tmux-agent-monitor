#!/usr/bin/env bash
# tmux-agent-monitor — popup.sh
# A point-in-time picker meant to run inside `tmux display-popup -E`.
# Uses fzf when available; otherwise falls back to the live TUI.
set -u
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
. "$DIR/lib.sh"
. "$DIR/helpers.sh"

icons="$(get_tmux_option @agent_monitor_icons unicode)"

if ! command -v fzf >/dev/null 2>&1; then
  exec "$DIR/tui.sh"   # graceful degradation: live TUI handles navigation too
fi

# Build fzf rows: hidden pane_id in field 1, colored display in field 2.
rows="$(
  "$DIR/collect.sh" | while IFS=$'\t' read -r pid sess win wname st unseen agent dtitle; do
    eff="$(cm_effective_status "$st" "$unseen")"
    badge="$(cm_badge "$eff" "$icons")"
    printf '%s\t\e[1m%-10s\e[0m w%-2s  %-26s \e[35m%-8s\e[0m %s\n' \
      "$pid" "$sess" "$win" "$badge" "$agent" "$dtitle"
  done
)"

if [ -z "$rows" ]; then
  printf '\n  No coding-agent sessions are running.\n\n  (press any key to close)\n'
  read -rsn1 _ || true
  exit 0
fi

sel="$(printf '%s\n' "$rows" | fzf \
  --ansi --no-sort --reverse --delimiter=$'\t' --with-nth=2 \
  --prompt='agent ❯ ' \
  --header='↑↓/jk move · enter jump · esc cancel' \
  --info=inline --height=100% --border=rounded)"

pid="${sel%%$'\t'*}"
[ -n "$pid" ] && "$DIR/jump.sh" "$pid"
