#!/usr/bin/env bash
# tmux-agent-monitor — TPM entry point.
# Binds the popup and installs a focus hook. Status detection needs no setup;
# desktop notifications are opt-in via hooks/install.sh (see README).
CURRENT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
. "$CURRENT_DIR/scripts/helpers.sh"

key="$(get_tmux_option @agent_monitor_key a)"
pw="$(get_tmux_option @agent_monitor_popup_width 70%)"
ph="$(get_tmux_option @agent_monitor_popup_height 60%)"

# prefix + <key> → popup dashboard (requires tmux >= 3.2 for display-popup)
tmux bind-key "$key" display-popup -E -w "$pw" -h "$ph" "$CURRENT_DIR/scripts/popup.sh"

# Clear a pane's "unseen" badge when you focus it.
# pane-focus-in is a pane-scoped hook → set with -gp. Append (never clobber a
# user's own hook), but only once so config reloads don't accumulate duplicates.
if ! tmux show-hooks -gp 2>/dev/null | grep -q 'tmux-agent-monitor'; then
  tmux set-hook -gpa pane-focus-in \
    "run-shell -b \"$CURRENT_DIR/scripts/state.sh seen '#{pane_id}'\""
fi
