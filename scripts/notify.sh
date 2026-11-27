#!/usr/bin/env bash
# tmux-agent-monitor — notify.sh <attention|done>
# Called by Claude Code hooks. Stamps per-pane state and fires a focus-aware,
# cross-platform desktop notification (suppressed when you're on that pane).
# Returns fast; the notification itself is backgrounded so it never blocks Claude.
set -u
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
. "$DIR/lib.sh"
. "$DIR/helpers.sh"

event="${1:-}"
pane="${TMUX_PANE:-}"
payload="$(cat 2>/dev/null)"   # Claude hook JSON on stdin (best-effort)
[ -n "$pane" ] || exit 0       # not inside tmux → nothing to track

# 1) stamp authoritative state
now="$(cm_now)"
case "$event" in
  attention) cm_state_set "$pane" state attention; cm_state_set "$pane" unseen 1; cm_state_set "$pane" ts "$now" ;;
  done)      cm_state_set "$pane" state idle;      cm_state_set "$pane" unseen 1; cm_state_set "$pane" ts "$now" ;;
  *) exit 0 ;;
esac

# 2) notification gates
[ "$(get_tmux_option @agent_monitor_notify on)" = "on" ] || exit 0
if [ "$event" = "done" ] && [ "$(get_tmux_option @agent_monitor_notify_done on)" != "on" ]; then exit 0; fi
cm_is_focused "$pane" && exit 0   # you're already looking at it

# 3) debounce identical back-to-back events
last_s="$(cm_state_get "$pane" last_notify_state)"
last_t="$(cm_state_get "$pane" last_notify_ts)"
if [ "$last_s" = "$event" ] && [ -n "$last_t" ] && [ $((now - last_t)) -lt "$CM_NOTIFY_DEBOUNCE" ]; then exit 0; fi
cm_state_set "$pane" last_notify_state "$event"
cm_state_set "$pane" last_notify_ts "$now"

# 4) compose + dispatch (backgrounded)
loc="$(cm_tmux display-message -p -t "$pane" '#{session_name}:#{window_name}' 2>/dev/null)"
agent="$(cm_tmux display-message -p -t "$pane" '#{pane_current_command}' 2>/dev/null)"
label="${agent:-Agent}"
extra="$(printf '%s' "$payload" | jq -r '.message // empty' 2>/dev/null || true)"
case "$event" in
  attention) title="⚠ ${label} needs you"; body="${loc}${extra:+ — $extra}" ;;
  done)      title="✓ ${label} done";      body="$loc" ;;
esac

cm_dispatch() {
  local t="$1" b="$2" jump="$DIR/jump.sh $pane"
  if command -v terminal-notifier >/dev/null 2>&1; then
    terminal-notifier -title "$t" -message "$b" -sound Glass -execute "$jump" >/dev/null 2>&1
  elif command -v osascript >/dev/null 2>&1; then
    osascript -e "display notification \"${b//\"/\\\"}\" with title \"${t//\"/\\\"}\" sound name \"Glass\"" >/dev/null 2>&1
  elif command -v notify-send >/dev/null 2>&1; then
    notify-send "$t" "$b" >/dev/null 2>&1
  else
    cm_tmux display-message "$t: $b" >/dev/null 2>&1 || true
  fi
}
cm_dispatch "$title" "$body" &
exit 0
