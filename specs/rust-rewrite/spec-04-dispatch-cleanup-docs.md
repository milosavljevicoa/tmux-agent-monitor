---
status: done
completed: 2026-11-29
---

# Spec 04 — main dispatch, bash removal, docs

## Goal
Wire the `main.rs` subcommand dispatcher, delete the old bash implementation, and update README/docs/CHANGELOG to the Rust binary and its new behavior.

## Context

This spec assembles the finished binary and cleans the repo. It depends on the public APIs from specs 01–03. Read the existing docs to rewrite (not invent) them:
- `README.md` — current install/usage.
- `docs/claude-hooks.md` — references `scripts/notify.sh` / `scripts/state.sh`; must point at the binary subcommands.
- `docs/sidebar.md` — references `agent-monitor` / `scripts/tui.sh`.
- `CHANGELOG.md` — add the rewrite entry.

### Dispatch contract (from the plan)
`src/main.rs`:
- No args → launch the TUI (spec 02's `run_tui`/entry).
- `collect` → spec 02's collect, print TSV.
- `hook working` → spec 03 `hook working`.
- `hook seen <pane_id>` → spec 03 `hook seen`.
- `notify attention` / `notify done` → spec 03 `notify`.
- `install-hooks [--prune-noisy]` → spec 03 `install_hooks`.
- `uninstall-hooks [--restore <file>]` → spec 03 `uninstall_hooks` (the `--restore` path too).
- Use `anyhow` for error flow; exit non-zero only where it makes sense (hooks should stay non-fatal / exit 0 like the bash did, so Claude is never blocked).
- Replace the temporary `main.rs` stub from spec 01.

### Docs facts that MUST change vs. the bash version
- Install: `cargo install --path .` (binary lands in `~/.cargo/bin`, already on PATH). Reinstall with `cargo install --path . --force`.
- Hook install/remove: `agent-monitor install-hooks [--prune-noisy]` and `agent-monitor uninstall-hooks [--restore <backup>]`. These edit `${CLAUDE_CONFIG_DIR:-~/.claude}/settings.json`, back it up to `settings.json.ccmon-backup.<timestamp>`, are idempotent, and record the binary's absolute path (`current_exe()` → `~/.cargo/bin/agent-monitor`). Note: if the binary moves, re-run `install-hooks`.
- The four Claude hook entries now map to binary subcommands: `Stop → notify done`, `Notification → notify attention`, `PermissionRequest → notify attention`, `UserPromptSubmit → hook working`.
- Uninstall the whole tool: `agent-monitor uninstall-hooks` then `cargo uninstall agent-monitor`.
- Notifications are now **Level 1 minimal**: one desktop notification on attention/done, suppressed when you're already focused on that pane (focus-suppression kept), but with no debounce and no click-to-jump. Document this as a temporary downgrade to be redesigned later.
- `@agent_monitor_notify_done` is **removed**. The only notification switch is the master `@agent_monitor_notify` (on|off).
- Config options still read: `@agent_monitor_commands`, `@agent_monitor_refresh` (1.5), `@agent_monitor_icons` (unicode|ascii), `@agent_monitor_notify` (on|off). Env overrides still honored: `CM_STATE_DIR`, `CM_ATTENTION_TTL` (21600), `CM_AGENTS_DEFAULT`, `CLAUDE_CONFIG_DIR`.
- The sidebar self-registers the tmux `pane-focus-in` hook at startup (no plugin, nothing to install) — keep that note; just ensure any script-path references become the binary.
- No more `jq` dependency (settings editing is now native).

## Out of scope
- Any module logic (specs 01–03 own it). This spec only wires `main.rs` and touches docs/repo files.

## Steps
1. Write `src/main.rs` with the subcommand dispatch above (replacing the spec-01 stub). Argument parsing can be hand-rolled or use `std::env::args` directly — no new dependency required unless you choose `clap` (not in the planned dep list; prefer no new dep).
2. Delete the bash implementation: `bin/`, `scripts/`, `hooks/` directories.
3. Rewrite `README.md`: install via `cargo install --path .`, usage (`agent-monitor`, `collect`, `install-hooks`, `uninstall-hooks`), the minimal-notify note, removal of `@agent_monitor_notify_done`, config/env table, uninstall instructions.
4. Update `docs/claude-hooks.md`: replace the `scripts/notify.sh`/`scripts/state.sh` references with the binary subcommands and the `install-hooks`/`uninstall-hooks` commands; drop the `jq` requirement; note Level-1 minimal notifications and the removed `@agent_monitor_notify_done`.
5. Update `docs/sidebar.md`: ensure all launch references use the `agent-monitor` binary (drop `scripts/tui.sh`); keep the outside-tmux guidance and tuning options (still valid).
6. Add a `CHANGELOG.md` entry for the Rust rewrite: single self-contained Rust binary installed via `cargo install --path .`; folded the two bash hook installers into `install-hooks`/`uninstall-hooks` (no jq); per-pane JSON state; notifications downgraded to Level 1 minimal (temporary); `@agent_monitor_notify_done` removed.
7. Ensure `cargo build`, `cargo test`, and `cargo install --path .` succeed and the installed binary runs all subcommands.

## Acceptance criteria
- `cargo build` and `cargo test` pass; `cargo install --path .` installs `agent-monitor`.
- `agent-monitor` (no args) launches the TUI; `agent-monitor collect` prints TSV; `agent-monitor install-hooks` writes the four entries into settings.json with a backup; `agent-monitor uninstall-hooks` removes them; `--prune-noisy` and `--restore` work.
- `bin/`, `scripts/`, `hooks/` are deleted; no remaining references to those paths in README/docs.
- README documents exactly `cargo install --path .`, `--force` reinstall, `install-hooks`/`uninstall-hooks`, `cargo uninstall agent-monitor`, the Level-1 notify note, and the removed `@agent_monitor_notify_done`.
- `docs/claude-hooks.md` and `docs/sidebar.md` reference binary subcommands, not script paths; no `jq` requirement remains.
- `CHANGELOG.md` has the rewrite entry noting the dropped `@agent_monitor_notify_done` and the temporary notification downgrade.

## Dependencies
- Specs 01, 02, and 03 must merge first (main.rs dispatches into all of them).
