Rewrite the whole bash project as one Rust binary `agent-monitor`, installed via `cargo install --path .`. Behavior parity with today, except notifications drop to minimal (Level 1), and `@agent_monitor_notify_done` is removed.

1. Project scaffolding
- Add `Cargo.toml` (edition 2021, bin `agent-monitor`, deps: `ratatui`, `crossterm`, `serde` w/ derive, `serde_json`, `anyhow`).
- Add `target/` to `.gitignore`.

2. `src/tmux.rs` — tmux CLI wrapper
- Resolve tmux (`tmux`, else `/opt/homebrew/bin/tmux`, else `/usr/local/bin/tmux`); shell out via `std::process::Command`.
- Helpers: `list_panes()` (`list-panes -a -F '…'`), `display_message`, `switch_client`, `select_pane`, `show_option` (for `@agent_monitor_*`), `set_hook`/`show_hooks`.

3. `src/status.rs` — classification + presentation (pure, unit-tested)
- `title_status(title) -> Working|Idle|Unknown`: byte/char match — braille U+2800–28FF = working, U+2733 `✳` = idle.
- `title_text(title)`: strip a recognized leading glyph + space.
- `effective_status(status, unseen)`: `idle + unseen → done`.
- `icon(eff, mode)` and `badge(eff, mode)` for `unicode`/`ascii`.

4. `src/state.rs` — per-pane JSON state (unit-tested)
- `PaneState { state, unseen, ts, last_notify_state, last_notify_ts }`, serde.
- Dir `CM_STATE_DIR` (default `${XDG_STATE_HOME:-~/.local/state}/tmux-agent-monitor`), file `pane-<id>.json`.
- `load`, `save` (temp+rename atomic), `set_*` helpers, `gc(live_ids)` deletes orphan files.
- `fresh(ts)` against `CM_ATTENTION_TTL` (default 21600).

5. `src/collect.rs` — data source (parity with `collect.sh`)
- Read agent list from `@agent_monitor_commands` or default set.
- For each pane whose `pane_current_command` is an agent: compute status by precedence — live spinner → fresh stamped `attention` → idle glyph → last stamped state → else `running`.
- Return rows (`pane_id, session, win_index, win_name, status, unseen, agent, display_title`), sorted by session then window index.
- `collect` subcommand prints TSV (debug escape hatch).

6. `src/tui.rs` — ratatui sidebar
- crossterm raw mode + alt screen; ratatui draw.
- Width-adaptive: icon-only when narrow, full badge when wide; rows grouped by session header; selection marker.
- Keys: j/k + ↑/↓ move, Enter jump, r refresh, q quit. Timer tick = `@agent_monitor_refresh` (default 1.5s); refresh only on tick/`r`, not per keypress.
- On startup: gc each tick, and register the focus hook once.
- Jump logic (from `jump.sh`): resolve `session:window`, clear `unseen`, `switch-client` (most-recently-active client when outside tmux) + `select-pane`.

7. `src/hooks.rs` — focus hook + Claude hooks + notify + state stamping
- `install_focus_hook()`: register tmux `pane-focus-in` → `<exe> hook seen '#{pane_id}' # tmux-agent-monitor`, appended (`-gpa`), deduped by the comment tag.
- `hook working` (reads `$TMUX_PANE`): stamp `state=working, unseen=0, ts=now`.
- `hook seen <pane>`: stamp `unseen=0`.
- `notify <attention|done>` (reads `$TMUX_PANE`, Claude JSON on stdin): KEEP the "waiting for your input" → `done` reclassify; stamp state (`attention`→state=attention,unseen=1,ts; `done`→state=idle,unseen=1,ts). Then, if `@agent_monitor_notify = on` AND the pane is not currently focused (keep `cm_is_focused` suppression), fire ONE minimal desktop notification by shelling out (`terminal-notifier` → `osascript` on macOS, `notify-send` on Linux, else tmux message). No debounce, no click-to-jump.
- `install_hooks(prune_noisy)` / `uninstall_hooks()`: parse/edit `~/.claude/settings.json` (`CLAUDE_CONFIG_DIR` aware) with `serde_json`; back up before write; idempotent; preserve other hooks; record `current_exe()` absolute path in the commands; `--prune-noisy` removes plain Stop/Notification notifier lines. Entries: `Stop → notify done`, `Notification → notify attention`, `PermissionRequest → notify attention`, `UserPromptSubmit → hook working`.

8. `src/main.rs` — subcommand dispatch
- No args → TUI. Else: `collect`, `hook <working|seen>`, `notify <attention|done>`, `install-hooks [--prune-noisy]`, `uninstall-hooks`.

9. Remove bash + update docs
- Delete `bin/`, `scripts/`, `hooks/`.
- Rewrite `README.md` install/usage (`cargo install --path .`, `install-hooks`, minimal-notify note, `@agent_monitor_notify_done` removed).
- Update `docs/claude-hooks.md`, `docs/sidebar.md`, `CHANGELOG.md`.

Risks: install-hooks rewrites settings.json (back up, idempotent, preserve others); hook commands hard-code current_exe() (re-run install-hooks if binary moves); parse tmux -F defensively; losing click-to-jump/focus-suppress is intentional temporary downgrade.
Complexity: Medium.
