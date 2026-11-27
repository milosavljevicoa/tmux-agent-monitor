#!/usr/bin/env bash
# tmux-agent-monitor — tui.sh
# Always-on live dashboard, designed to sit in a narrow sidebar split.
# Best run OUTSIDE tmux (e.g. a Ghostty split) so Enter switches your MAIN
# tmux client to the selected window while this pane stays put.
# Keys: j/k or ↑/↓ move · enter jump · r refresh · q quit
set -u
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
. "$DIR/lib.sh"
. "$DIR/helpers.sh"

refresh="$(get_tmux_option @agent_monitor_refresh 1.5)"
icons="$(get_tmux_option @agent_monitor_icons unicode)"
sel=0

# Make focusing an agent pane inside tmux clear its "unseen"/done badge. Done
# here (not in a tmux plugin) so there's nothing to install — it re-applies on
# every launch and survives tmux server restarts.
cm_install_focus_hook

# bash 3.2 (macOS default) only accepts integer `read -t` timeouts and lacks
# mapfile — pick timeouts accordingly so we run everywhere.
if [ "${BASH_VERSINFO[0]:-3}" -ge 4 ]; then
  RT="$refresh"; ESC_T="0.01"
else
  RT="${refresh%%.*}"; { [ -n "$RT" ] && [ "$RT" -ge 1 ] 2>/dev/null; } || RT=1; ESC_T="1"
fi

# Put the terminal in a key-at-a-time mode for the whole session so keystrokes
# that arrive while we're drawing or jumping don't leak onto screen. We disable
# BOTH echo and canonical mode: echo-off alone (with icanon on) matches the
# password-prompt heuristic that makes terminals like Ghostty show a lock icon;
# -echo -icanon together is the normal raw-TUI state and shows no lock.
CM_STTY="$(stty -g 2>/dev/null)"
cleanup() {
  printf '\e[?25h\e[?1049l'
  if [ -n "$CM_STTY" ]; then stty "$CM_STTY" 2>/dev/null; else stty echo icanon 2>/dev/null; fi
}
trap cleanup EXIT INT TERM
stty -echo -icanon 2>/dev/null
printf '\e[?1049h\e[?25l'   # alt screen, hide cursor

# trunc <string> <max-cols> -> string clipped to width with an ellipsis
trunc() {
  local s="$1" w="$2"
  [ "$w" -lt 1 ] && { printf ''; return; }
  if [ "${#s}" -gt "$w" ]; then printf '%.*s…' "$((w - 1))" "$s"; else printf '%s' "$s"; fi
}

# collect_data — refresh the cached list of panes (spawns collect.sh). Call this
# only on the timer tick and manual refresh, NOT on every keypress.
collect_data() {
  cm_state_gc
  LINES=(); PIDS=()
  local _l
  while IFS= read -r _l; do
    LINES+=("$_l"); PIDS+=("${_l%%$'\t'*}")
  done < <("$DIR/collect.sh")
  N=${#LINES[@]}
  (( N > 0 && sel >= N )) && sel=$((N - 1))
  (( sel < 0 )) && sel=0
}

# draw — paint the cached data in a single write, with no full-screen clear:
# home the cursor, erase each line to EOL (\e[K), then erase anything below
# (\e[J). This removes the flash and makes navigation instant.
draw() {
  local cols wide showagent i prev out line pid sess win wname st unseen agent dtitle eff icon mark badge
  cols="$(tput cols 2>/dev/null || echo 40)"
  wide=0; (( cols >= 52 )) && wide=1
  showagent=0; (( cols >= 40 )) && showagent=1   # show the agent tag when there's room

  out=$'\e[H'
  out+=$'\e[1;36m Agents\e[0m \e[2m'"$N"$' active\e[0m\e[K\n'
  out+=$'\e[2m'; out+="$(printf '─%.0s' $(seq 1 "$cols"))"; out+=$'\e[0m\e[K\n'

  if (( N == 0 )); then
    out+=$'\e[K\n \e[2m'"$(trunc 'Waiting for agents…' "$((cols - 2))")"$'\e[0m\e[K\n'
  else
    i=0; prev=''
    for line in "${LINES[@]}"; do
      IFS=$'\t' read -r pid sess win wname st unseen agent dtitle <<<"$line"
      if [ "$sess" != "$prev" ]; then
        out+=$'\e[K\n \e[1m'"$(trunc "$sess" "$((cols - 2))")"$'\e[0m\e[K\n'; prev="$sess"
      fi
      eff="$(cm_effective_status "$st" "$unseen")"
      mark='  '; (( i == sel )) && mark=$'\e[1m›\e[0m '
      local tag=''; (( showagent )) && tag="\e[35m${agent}\e[0m "
      if (( wide )); then
        badge="$(cm_badge "$eff" "$icons")"
        out+="$(printf ' %sw%-2s %-18s %b\e[2m%s\e[0m' "$mark" "$win" "$badge" "$tag" "$(trunc "$dtitle" "$((cols - 26 - ${#agent} - 1))")")"$'\e[K\n'
      else
        icon="$(cm_icon "$eff" "$icons")"
        out+="$(printf ' %s%s w%-2s %b\e[2m%s\e[0m' "$mark" "$icon" "$win" "$tag" "$(trunc "$dtitle" "$((cols - 8 - (showagent * (${#agent} + 1))))")")"$'\e[K\n'
      fi
      ((i++))
    done
  fi
  out+=$'\e[K\n \e[2m'"$( (( cols >= 34 )) && echo 'j/k move · ↵ jump · r · q' || echo 'j/k ↵ q' )"$'\e[0m\e[K'
  out+=$'\e[J'   # clear anything left over from a previous, taller frame
  printf '%s' "$out"
}

collect_data; draw
while :; do
  if IFS= read -rsn1 -t "$RT" key; then
    if [ "$key" = $'\e' ]; then IFS= read -rsn2 -t "$ESC_T" rest || true; key="$key$rest"; fi
    case "$key" in
      q|Q)          break ;;
      ''|$'\n')     (( ${#PIDS[@]} )) && "$DIR/jump.sh" "${PIDS[$sel]}" ;;
      j|$'\e[B')    ((sel++)); (( sel >= N )) && sel=$((N - 1)); (( sel < 0 )) && sel=0; draw ;;
      k|$'\e[A')    ((sel--)); (( sel < 0 )) && sel=0; draw ;;
      r|R)          collect_data; draw ;;
    esac
  else
    collect_data; draw   # timer tick: this is the only periodic refresh
  fi
done
