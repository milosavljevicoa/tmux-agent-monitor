#!/usr/bin/env bash
# tmux-agent-monitor — collect.sh
# The single read-only data source. Emits one TSV row per coding-agent pane:
#   pane_id \t session \t win_index \t win_name \t status \t unseen \t agent \t display_title
# status ∈ {working, attention, done(idle+unseen), idle, running}.
# Sorted by session, then window index.
set -u
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
. "$DIR/lib.sh"
. "$DIR/helpers.sh"

# Which commands count as agents (space-separated pane_current_command names).
AGENTS="$(get_tmux_option @agent_monitor_commands "")"
[ -n "$AGENTS" ] || AGENTS="$CM_AGENTS_DEFAULT"

cm_tmux list-panes -a -F \
  '#{pane_current_command}	#{pane_id}	#{session_name}	#{window_index}	#{window_name}	#{pane_title}' \
  2>/dev/null |
while IFS=$'\t' read -r cmd pid sess win wname title; do
  case " $AGENTS " in *" $cmd "*) ;; *) continue ;; esac
  agent="$cmd"

  tstatus="$(cm_title_status "$title")"
  sstate="$(cm_state_get "$pid" state)"
  sts="$(cm_state_get "$pid" ts)"
  unseen="$(cm_state_get "$pid" unseen)"

  # Precedence: a live spinner (in the title) means working — this self-heals a
  # stale attention flag; else a fresh attention flag from a hook; else the
  # title's idle glyph; else the last state a hook stamped. If none of those
  # apply, the agent is present but its state is unknown → "running".
  # (working/idle/attention/done come from agents that expose state, like Claude
  # Code via its title glyph + hooks; other agents just show as running.)
  if [ "$tstatus" = "working" ]; then st="working"
  elif [ "$sstate" = "attention" ] && cm_fresh "$sts"; then st="attention"
  elif [ "$tstatus" = "idle" ]; then st="idle"
  elif [ -n "$sstate" ]; then st="$sstate"
  else st="running"; fi

  printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' \
    "$pid" "$sess" "$win" "$wname" "$st" "${unseen:-0}" "$agent" "$(cm_title_text "$title")"
done | sort -t$'\t' -k2,2 -k3,3n
