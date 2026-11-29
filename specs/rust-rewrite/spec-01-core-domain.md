---
status: done
completed: 2026-11-29
---

# Spec 01 — Core domain: scaffolding, tmux wrapper, status, state

## Goal
Stand up the Cargo project and the three foundational modules — `tmux` (CLI wrapper), `status` (pure classification/presentation), and `state` (per-pane JSON) — that every other spec depends on.

## Context

This is the base layer of the Rust rewrite. Read these bash files for exact parity:
- `scripts/lib.sh` — `cm_tmux` resolution, config constants, `cm_state_*`, `cm_fresh`, `cm_title_status`, `cm_title_text`, `cm_effective_status`, `cm_icon`, `cm_badge`.
- `scripts/helpers.sh` — `get_tmux_option` (reads `tmux show-option -gqv <opt>`, falls back to default).
- `scripts/state.sh` — how `state`/`unseen`/`ts` keys are stamped (informs the setter helpers).

### Design decisions
- Single binary, shell out to the `tmux` CLI via `std::process::Command`; do NOT use a tmux crate. The `-F` format string is the stable interface.
- Keep the tmux-binary resolution fallback: `tmux` (via PATH) → `/opt/homebrew/bin/tmux` → `/usr/local/bin/tmux`. If none resolve, tmux calls fail gracefully (hooks/TUI must stay silent/non-fatal, so wrappers should return `Result`/`Option` rather than panic).
- State architecture is no-daemon, lock-free: ONE JSON FILE PER PANE. Each hook writes only its own pane's file. File name `pane-<id>.json` where `<id>` is the pane id with any leading `%` stripped (bash used `${1#%}`). Atomic write = write temp file then rename.
- The bash state file was `key=value` lines; the Rust version switches to JSON per pane (no existing users, no migration). `PaneState` fields map to the old keys: `state`, `unseen`, `ts`, `last_notify_state`, `last_notify_ts`.
- `last_notify_state` / `last_notify_ts` are kept in the struct for forward-compat but are NOT read or written by any current code path (the minimal notify path in spec 03 ignores them). Make them `Option` and `#[serde(default, skip_serializing_if = "Option::is_none")]` so absence is clean.

### Shared contracts (other specs depend on these names/signatures — keep them stable)

Scaffolding (prerequisite steps, folded in here — not separate specs):
- `Cargo.toml`: edition 2021, `[[bin]] name = "agent-monitor"`, deps `ratatui`, `crossterm`, `serde` (with `derive`), `serde_json`, `anyhow`. (`ratatui`/`crossterm` are unused until spec 02 but belong in the manifest now.)
- `.gitignore`: add `target/`.

`src/tmux.rs`:
- Resolve-and-run helper used by all tmux calls (e.g. `fn tmux() -> Command` or a run helper).
- `list_panes() -> ...` — runs `list-panes -a -F '<fmt>'`. The collect spec (02) needs the full per-pane format; expose a function that returns raw lines or parsed rows. Minimum: a function that runs a given `-F` format and returns stdout lines. The canonical collect format string (used in spec 02) is exactly:
  `#{pane_current_command}\t#{pane_id}\t#{session_name}\t#{window_index}\t#{window_name}\t#{pane_title}`
- `display_message(target, fmt) -> Option<String>` — wraps `display-message -p -t <target> '<fmt>'`.
- `switch_client(...)`, `select_pane(target)` — for jump (spec 02).
- `list_clients()` — runs `list-clients -F '#{client_activity} #{client_name}'` (for jump client selection, spec 02).
- `show_option(opt, default) -> String` — parity with `get_tmux_option`: `show-option -gqv <opt>`, non-empty stdout wins else `default`.
- `set_hook(...)` and `show_hooks() -> String` — for focus-hook registration (spec 03). Wrap `set-hook -gpa pane-focus-in ...` and `show-hooks -gp`.
- Keep the signatures ergonomic; specs 02 and 03 will call them. If you add/rename, both of those specs reference the names above, so document any change in the module.

`src/status.rs` (pure, no I/O):
- `enum TitleStatus { Working, Idle, Unknown }`.
- `fn title_status(title: &str) -> TitleStatus` — byte-level UTF-8 match on the LEADING glyph: braille spinner U+2800..U+28FF (UTF-8 `e2 a0..a3 xx`) → `Working`; sparkle U+2733 `✳` (UTF-8 `e2 9c b3`) → `Idle`; else `Unknown`. Empty title → `Unknown`.
- `fn title_text(title: &str) -> &str` (or `String`) — if `title_status` is not `Unknown`, strip the leading glyph plus the following space (bash `${1#* }` — strip up to and including the first space); else return the title unchanged.
- `fn effective_status(status: &str, unseen: u8) -> &str`/`String` — `idle` + `unseen == 1` → `done`; otherwise unchanged. Statuses in play: `working`, `attention`, `done`, `idle`, `running`.
- `fn icon(eff: &str, mode: IconMode) -> String` and `fn badge(eff: &str, mode: IconMode) -> String` — return the colored (ANSI) glyph / "ICON LABEL". Parity table:
  - working: `▶`/`>`, label `working`, cyan `\e[36m`
  - attention: `⚠`/`!`, label `needs attention`, bold red `\e[1;31m`
  - done: `✓`/`v`, label `done`, green `\e[32m`
  - running: `●`/`o`, label `running`, blue `\e[34m`
  - idle (default/`*`): `·`/`.`, label `idle`, dim `\e[2m`
  - reset `\e[0m`. `IconMode` is `Unicode | Ascii`; ascii swaps only the glyph. Note: spec 02's ratatui TUI will likely re-derive colors via ratatui `Style` rather than embed ANSI; `icon`/`badge` here are the parity reference and are used by the `collect` TSV / any ANSI contexts. Keep the glyph+label+color mapping in one place (e.g. a `fn status_style(eff) -> (glyph_unicode, glyph_ascii, label, color)`) so spec 02 can reuse it.

`src/state.rs`:
- `struct PaneState { state: Option<String>, unseen: u8, ts: Option<i64>, last_notify_state: Option<String>, last_notify_ts: Option<i64> }` with serde derives. Pick sensible defaults (`unseen` defaults to 0).
- State dir: `CM_STATE_DIR` env override, else `${XDG_STATE_HOME:-$HOME/.local/state}/tmux-agent-monitor`. Create it (best-effort) on use.
- `fn state_file(pane_id: &str) -> PathBuf` → `<dir>/pane-<id>.json`, id with leading `%` stripped.
- `fn load(pane_id) -> PaneState` — missing/invalid file → default `PaneState`.
- `fn save(pane_id, &PaneState)` — atomic: write to a temp path in the same dir, then rename.
- Setter helpers mirroring the hook stamps (load-modify-save), e.g. `set_working(id)` (state=working, unseen=0, ts=now), `set_seen(id)` (unseen=0), `set_attention(id)` (state=attention, unseen=1, ts=now), `set_done(id)` (state=idle, unseen=1, ts=now). These are consumed by spec 03; define them here so stamping logic lives with the data.
- `fn gc(live_ids: &[String])` — delete every `pane-*.json` whose id is not in `live_ids`.
- `fn fresh(ts: i64) -> bool` — `now - ts < CM_ATTENTION_TTL` where `CM_ATTENTION_TTL` env override defaults to `21600`.
- `fn now() -> i64` — unix seconds.
- Config/env constants referenced across specs: `CM_STATE_DIR`, `CM_ATTENTION_TTL` (21600), `CM_AGENTS_DEFAULT` (default list below), `CLAUDE_CONFIG_DIR` (used by spec 03). Default agent list: `claude codex copilot gemini aider cursor-agent opencode amp goose qwen crush`. Expose the default agent list and attention TTL where collect (spec 02) and hooks (spec 03) can read them (either here or in a small `config` module — your call, but keep it discoverable).

## Out of scope
- `collect.rs`, `tui.rs` (spec 02).
- `hooks.rs`, notify, settings.json installers, focus-hook *registration logic* beyond providing the `set_hook`/`show_hooks` tmux wrappers (spec 03).
- `main.rs` dispatch (spec 04 wires it; a minimal stub `fn main()` is fine here to make the crate compile, but final dispatch is spec 04 — coordinate: if you add a stub, spec 04 replaces it).
- README/docs/CHANGELOG and deleting bash (spec 04).

## Steps
1. Create `Cargo.toml` with the bin target and deps listed above.
2. Add `target/` to `.gitignore`.
3. Write `src/tmux.rs` with the resolution fallback and the wrapper functions listed under contracts.
4. Write `src/status.rs` with the enums/functions and the parity glyph/label/color table, plus unit tests.
5. Write `src/state.rs` with `PaneState`, paths, load/save (atomic), setters, `gc`, `fresh`, `now`, and the config constants, plus unit tests.
6. Add a minimal `src/main.rs` (temporary) that references the modules so `cargo build` succeeds. (Spec 04 replaces main with real dispatch.)
7. Ensure `cargo build` and `cargo test` pass.

## Acceptance criteria
- `cargo build` succeeds; `cargo test` passes.
- `src/status.rs` unit tests cover: `title_status` byte edge cases (a braille-prefixed title → Working; `✳ ` prefixed → Idle; plain text → Unknown; empty → Unknown; a non-`e2` leading byte → Unknown); `title_text` stripping (recognized glyph + space removed; unrecognized leading char left intact); `effective_status` (`idle`+`unseen==1`→`done`; `idle`+`unseen==0` stays `idle`; other statuses unchanged); `icon`/`badge` return the right glyph per mode for each status.
- `src/state.rs` unit tests cover: `PaneState` JSON round-trip (serialize then deserialize yields equal struct); atomic `save` then `load` returns the saved value; `fresh` true just under TTL and false past it; `gc` deletes a file whose id is absent from `live_ids` and keeps one present. (Use a temp dir via `CM_STATE_DIR` override to avoid touching the real state dir.)
- tmux wrapper functions compile and the resolution fallback picks the first existing binary; not unit-tested (thin wrapper, manual verification).

## Dependencies
None.
