#!/usr/bin/env bash
# tmux-agent-monitor — install Claude Code hooks (OPT-IN).
# Adds hooks that stamp per-pane state and fire focus-aware notifications.
# Idempotent. Backs up settings.json. Preserves all your other hooks.
#
#   hooks/install.sh                 # add our hooks
#   hooks/install.sh --prune-noisy   # also remove plain "notify on every Stop"
#                                    #   osascript/notify-send lines (avoids
#                                    #   double notifications)
set -eu

PLUGIN_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SCRIPTS="$PLUGIN_DIR/scripts"
SETTINGS="${CLAUDE_CONFIG_DIR:-$HOME/.claude}/settings.json"
PRUNE=false
[ "${1:-}" = "--prune-noisy" ] && PRUNE=true

command -v jq >/dev/null 2>&1 || { echo "error: jq is required for hook installation" >&2; exit 1; }
[ -f "$SETTINGS" ] || printf '{}\n' > "$SETTINGS"

backup="$SETTINGS.ccmon-backup.$(date +%Y%m%d%H%M%S)"
cp "$SETTINGS" "$backup"

tmp="$SETTINGS.ccmon.tmp.$$"
jq \
  --arg notify "$SCRIPTS/notify.sh" \
  --arg state  "$SCRIPTS/state.sh" \
  --argjson prune "$PRUNE" '
  def clean($sub): map(.hooks |= map(select((.command // "") | contains($sub) | not)))
                 | map(select((.hooks|length) > 0));
  .hooks //= {}
  # idempotency: drop any previously-installed entries of ours
  | .hooks.Stop              = ((.hooks.Stop // [])              | clean("tmux-agent-monitor"))
  | .hooks.Notification      = ((.hooks.Notification // [])      | clean("tmux-agent-monitor"))
  | .hooks.PermissionRequest = ((.hooks.PermissionRequest // []) | clean("tmux-agent-monitor"))
  | .hooks.UserPromptSubmit  = ((.hooks.UserPromptSubmit // [])  | clean("tmux-agent-monitor"))
  # optional: remove plain built-in notification spam so ours is the only one
  | (if $prune then
        .hooks.Stop         = ((.hooks.Stop // [])         | clean("display notification \"Done\"") | clean("notify-send"))
      | .hooks.Notification = ((.hooks.Notification // []) | clean("display notification") | clean("notify-send"))
     else . end)
  # add ours
  | .hooks.Stop              += [ {hooks:[{type:"command", command:($notify + " done")}]} ]
  | .hooks.Notification      += [ {hooks:[{type:"command", command:($notify + " attention")}]} ]
  | .hooks.PermissionRequest += [ {hooks:[{type:"command", command:($notify + " attention")}]} ]
  | .hooks.UserPromptSubmit  += [ {hooks:[{type:"command", command:($state + " working")}]} ]
' "$SETTINGS" > "$tmp"

jq empty "$tmp"            # validate before swapping in
mv "$tmp" "$SETTINGS"

echo "Installed Claude Code hooks into $SETTINGS"
echo "Backup saved to $backup"
$PRUNE && echo "Pruned plain built-in notification hooks (--prune-noisy)."
echo "Restart or /hooks-reload your Claude Code sessions to pick them up."
