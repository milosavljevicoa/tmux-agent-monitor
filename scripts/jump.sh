#!/usr/bin/env bash
# tmux-agent-monitor — jump.sh <pane_id>
# Switch the right client to the pane's session/window and focus it.
set -u
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
. "$DIR/lib.sh"

pid="${1:-}"; [ -n "$pid" ] || exit 0
target="$(cm_tmux display-message -p -t "$pid" '#{session_name}:#{window_index}' 2>/dev/null)" || exit 0
[ -n "$target" ] || exit 0

cm_state_set "$pid" unseen 0   # looking at it clears the "unseen" badge

if [ -n "${TMUX:-}" ]; then
  # Invoked from inside tmux (e.g. a popup): act on the current client.
  cm_tmux switch-client -t "$target" 2>/dev/null
else
  # Invoked from outside tmux (e.g. an always-on side pane in another terminal):
  # switch the most-recently-active client instead.
  client="$(cm_tmux list-clients -F '#{client_activity} #{client_name}' 2>/dev/null \
            | sort -rn | awk 'NR==1{print $2}')"
  [ -n "$client" ] && cm_tmux switch-client -c "$client" -t "$target" 2>/dev/null
fi
cm_tmux select-pane -t "$pid" 2>/dev/null
