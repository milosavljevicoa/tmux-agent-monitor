#!/usr/bin/env bash
# tmux-agent-monitor — state.sh
# Thin CLI used by Claude Code hooks and the tmux focus hook.
#   state.sh working        # from UserPromptSubmit hook ($TMUX_PANE in env)
#   state.sh seen <pane_id> # from tmux pane-focus-in hook
set -u
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
. "$DIR/lib.sh"

case "${1:-}" in
  working)
    pane="${TMUX_PANE:-}"; [ -n "$pane" ] || exit 0
    cm_state_set "$pane" state  working
    cm_state_set "$pane" unseen 0
    cm_state_set "$pane" ts "$(cm_now)"
    ;;
  seen)
    pane="${2:-}"; [ -n "$pane" ] || exit 0
    cm_state_set "$pane" unseen 0
    ;;
esac
exit 0
