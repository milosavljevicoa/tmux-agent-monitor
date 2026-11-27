#!/usr/bin/env bash
# tmux-agent-monitor — remove the Claude Code hooks this plugin installed.
# Only removes entries referencing this plugin; your other hooks are untouched.
# Pruned built-ins (if you used --prune-noisy) are not auto-restored — use a
# backup file: hooks/uninstall.sh --restore <settings.json.ccmon-backup.*>
set -eu
SETTINGS="${CLAUDE_CONFIG_DIR:-$HOME/.claude}/settings.json"
command -v jq >/dev/null 2>&1 || { echo "error: jq is required" >&2; exit 1; }

if [ "${1:-}" = "--restore" ] && [ -n "${2:-}" ]; then
  [ -f "$2" ] || { echo "error: backup not found: $2" >&2; exit 1; }
  cp "$2" "$SETTINGS"; echo "Restored $SETTINGS from $2"; exit 0
fi

[ -f "$SETTINGS" ] || { echo "nothing to do: $SETTINGS missing"; exit 0; }
tmp="$SETTINGS.ccmon.tmp.$$"
jq '
  def clean($sub): map(.hooks |= map(select((.command // "") | contains($sub) | not)))
                 | map(select((.hooks|length) > 0));
  if .hooks then
    .hooks |= with_entries(.value |= clean("tmux-agent-monitor"))
  else . end
' "$SETTINGS" > "$tmp"
jq empty "$tmp"; mv "$tmp" "$SETTINGS"
echo "Removed tmux-agent-monitor hooks from $SETTINGS"
