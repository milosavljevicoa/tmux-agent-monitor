#!/usr/bin/env bash
# tmux-agent-monitor — TPM entry point.
# Installs a focus hook. Status detection needs no setup; the dashboard runs as
# an always-on side pane via `agent-monitor` (see README). Desktop notifications
# are opt-in via hooks/install.sh.
CURRENT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
. "$CURRENT_DIR/scripts/helpers.sh"

# Clear a pane's "unseen" badge when you focus it.
# pane-focus-in is a pane-scoped hook → set with -gp. Append (never clobber a
# user's own hook), but only once so config reloads don't accumulate duplicates.
if ! tmux show-hooks -gp 2>/dev/null | grep -q 'tmux-agent-monitor'; then
  tmux set-hook -gpa pane-focus-in \
    "run-shell -b \"$CURRENT_DIR/scripts/state.sh seen '#{pane_id}'\""
fi
