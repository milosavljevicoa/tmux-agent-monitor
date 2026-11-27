#!/usr/bin/env bash
# tmux-agent-monitor — shared library
# Dependency-light: uses only tmux, coreutils (od/awk/sort), and a POSIX shell.

# --- config (all overridable via env) ---------------------------------------
CM_STATE_DIR="${CM_STATE_DIR:-${XDG_STATE_HOME:-$HOME/.local/state}/tmux-agent-monitor}"
CM_ATTENTION_TTL="${CM_ATTENTION_TTL:-21600}"   # trust an attention flag for 6h
CM_NOTIFY_DEBOUNCE="${CM_NOTIFY_DEBOUNCE:-4}"   # seconds between repeat notifications
# Default set of coding-agent CLIs to look for, matched against
# pane_current_command. Override with the @agent_monitor_commands tmux option.
# Only agents that run as a distinctly-named binary are detectable this way;
# agents that appear as "node"/"python" can't be matched by name without false
# positives, so they're left out of the default.
CM_AGENTS_DEFAULT="${CM_AGENTS_DEFAULT:-claude codex copilot gemini aider cursor-agent opencode amp goose qwen crush}"

mkdir -p "$CM_STATE_DIR" 2>/dev/null || true

# Resolve tmux even when invoked from a hook with a thin PATH.
cm_tmux() {
  if command -v tmux >/dev/null 2>&1; then command tmux "$@"
  elif [ -x /opt/homebrew/bin/tmux ]; then /opt/homebrew/bin/tmux "$@"
  elif [ -x /usr/local/bin/tmux ]; then /usr/local/bin/tmux "$@"
  else return 127; fi
}

# Register the pane-focus-in hook that clears a pane's "unseen" badge when you
# focus it inside tmux. The sidebar calls this at startup, so the hook rides on
# the running server and re-applies after a tmux restart — no plugin or config
# line needed. pane-focus-in is pane-scoped, so it needs -gp (see show-hooks
# -gp). We append (-a) to never clobber a user's own hook, tag the command with
# an inert "# tmux-agent-monitor" comment so the dedupe guard works regardless
# of install path, and stay silent/non-fatal when no tmux server is running.
cm_install_focus_hook() {
  command -v tmux >/dev/null 2>&1 || return 0
  cm_tmux show-hooks -gp 2>/dev/null | grep -q 'tmux-agent-monitor' && return 0
  local scripts; scripts="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
  cm_tmux set-hook -gpa pane-focus-in \
    "run-shell -b \"$scripts/state.sh seen '#{pane_id}' # tmux-agent-monitor\"" \
    2>/dev/null || true
}

cm_now() { date +%s; }

cm_fresh() { # cm_fresh <ts> -> 0 if within TTL
  [ -n "$1" ] || return 1
  [ $(( $(cm_now) - $1 )) -lt "$CM_ATTENTION_TTL" ]
}

# --- per-pane state files ----------------------------------------------------
# $CM_STATE_DIR/pane-<id>  with key=value lines.
cm_state_file() { printf '%s/pane-%s' "$CM_STATE_DIR" "${1#%}"; }

cm_state_get() { # <pane_id> <key>
  local f; f="$(cm_state_file "$1")"
  [ -f "$f" ] || return 0
  awk -F= -v k="$2" '$1==k{sub(/^[^=]*=/,"");print;exit}' "$f"
}

cm_state_set() { # <pane_id> <key> <value>
  local id="$1" key="$2" val="$3" f tmp
  f="$(cm_state_file "$id")"; tmp="$f.$$"
  { [ -f "$f" ] && grep -v "^$key=" "$f" 2>/dev/null; printf '%s=%s\n' "$key" "$val"; } >"$tmp" 2>/dev/null \
    && mv "$tmp" "$f" 2>/dev/null || rm -f "$tmp" 2>/dev/null
}

# Remove state files for panes that no longer exist.
cm_state_gc() {
  local live f id
  live="$(cm_tmux list-panes -a -F '#{pane_id}' 2>/dev/null | tr -d '%' | tr '\n' ' ')"
  for f in "$CM_STATE_DIR"/pane-*; do
    [ -e "$f" ] || continue
    id="${f##*/pane-}"
    case " $live " in *" $id "*) : ;; *) rm -f "$f" 2>/dev/null ;; esac
  done
}

# --- focus -------------------------------------------------------------------
# 0 if <pane_id> is the active pane of the active window of an attached session.
cm_is_focused() {
  local f
  f="$(cm_tmux display-message -p -t "$1" \
        '#{pane_active}#{window_active}#{session_attached}' 2>/dev/null)" || return 1
  case "$f" in 11[1-9]*) return 0 ;; *) return 1 ;; esac
}

# --- title-glyph classification (no interpreter; byte-level UTF-8) ------------
# Claude Code encodes live state in the pane title's leading glyph:
#   braille spinner  U+2800..U+28FF  (UTF-8: e2 a0..a3 xx)  = working
#   sparkle  U+2733  ✳               (UTF-8: e2 9c b3)      = idle/waiting
# cm_title_status "<title>" -> working | idle | (empty = unknown)
cm_title_status() {
  [ -n "$1" ] || return 0
  local b1 b2 b3
  set -- $(printf '%s' "$1" | od -An -tx1 2>/dev/null)
  b1="$1"; b2="$2"; b3="$3"
  if [ "$b1" = "e2" ]; then
    case "$b2" in
      a0|a1|a2|a3) printf 'working'; return 0 ;;
      9c) [ "$b3" = "b3" ] && { printf 'idle'; return 0; } ;;
    esac
  fi
  return 0
}

# Strip a recognized leading glyph (+ following space) for clean display.
cm_title_text() {
  if [ -n "$(cm_title_status "$1")" ]; then printf '%s' "${1#* }"; else printf '%s' "$1"; fi
}

# --- status presentation -----------------------------------------------------
# Effective display status folds "idle + unseen" into "done".
cm_effective_status() { # <status> <unseen> -> working|attention|done|idle
  if [ "$1" = "idle" ] && [ "$2" = "1" ]; then printf 'done'; else printf '%s' "$1"; fi
}

# cm_icon <eff_status> <icons:unicode|ascii> -> colored status icon only
cm_icon() {
  local s="$1" mode="${2:-unicode}" c icon r=$'\e[0m'
  case "$s" in
    working)   c=$'\e[36m';   icon='▶' ;;
    attention) c=$'\e[1;31m'; icon='⚠' ;;
    done)      c=$'\e[32m';   icon='✓' ;;
    running)   c=$'\e[34m';   icon='●' ;;
    *)         c=$'\e[2m';    icon='·' ;;
  esac
  if [ "$mode" = "ascii" ]; then
    case "$s" in working) icon='>';; attention) icon='!';; done) icon='v';; running) icon='o';; *) icon='.';; esac
  fi
  printf '%s%s%s' "$c" "$icon" "$r"
}

# cm_badge <eff_status> <icons:unicode|ascii> -> colored "ICON LABEL"
cm_badge() {
  local s="$1" mode="${2:-unicode}" c icon label r=$'\e[0m'
  case "$s" in
    working)   c=$'\e[36m';   icon='▶'; label='working'         ;;
    attention) c=$'\e[1;31m'; icon='⚠'; label='needs attention' ;;
    done)      c=$'\e[32m';   icon='✓'; label='done'            ;;
    running)   c=$'\e[34m';   icon='●'; label='running'         ;;
    *)         c=$'\e[2m';    icon='·'; label='idle'            ;;
  esac
  if [ "$mode" = "ascii" ]; then
    case "$s" in working) icon='>';; attention) icon='!';; done) icon='v';; running) icon='o';; *) icon='.';; esac
  fi
  printf '%s%s %s%s' "$c" "$icon" "$label" "$r"
}
