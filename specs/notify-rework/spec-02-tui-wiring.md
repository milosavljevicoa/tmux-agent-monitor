---
status: done
completed: 2026-11-29
scope: notify-rework
spec: 02-tui-wiring
---

# Spec 02 — Wire the Notifier into the always-on sidebar loop

## Goal

Drive the notifier engine from the sidebar TUI: seed its snapshot once at startup, then call `on_tick` on every tick-driven and manual (`r`) refresh, and register the new `notify` module in `main.rs`.

## Context

The engine and its public API are built in spec 01. This spec only consumes that API from a different file (`src/tui.rs`) plus a one-line module registration and a doc-comment fix in `src/main.rs` — reviewable independently of the engine internals.

### Files and anchors to read first

- `src/tui.rs` — `run()` entry (`src/tui.rs:27-41`), `parse_refresh` (`:44-51`), the `App` struct (`:95-100`), `App::new` (`:103-110`), the event/tick loop `App::run` (`:112-147`), and `refresh_data` (`:151-156`). `std::time::{Duration, Instant}` is already imported (`:10`).
- `src/main.rs` — module list (`src/main.rs:13-19`), the `notify` doc-comment line (`:9`), and the dispatch arm `["notify", event @ ...]` (`:65-68`) which stays unchanged.
- `src/config.rs` — `NOTIFY_WINDOW_DEFAULT_SECS` constant added in spec 01.
- `src/tmux.rs:91` — `show_option(opt, default)`.

### Cross-file contract consumed from spec 01

- `crate::notify::Notifier` with `Notifier::new(Duration)`, `seed(&[Row])`, `on_tick(&[Row], Instant)`.
- `config::NOTIFY_WINDOW_DEFAULT_SECS: f64`.

### Design decisions

- Startup must not flood: the first `refresh_data()` is followed by `seed` (no alerts). The notifier call is kept OUT of the seed path.
- `on_tick` runs only when the pane list is actually refreshed — i.e. on a tick or the `r` key. Pure navigation (`j`/`k`) does not refresh and must not notify.
- The window option is read once in `run()` (like `@agent_monitor_refresh`), parsed with a fractional-seconds parser, fallback to `NOTIFY_WINDOW_DEFAULT_SECS`.

## Out of scope

- The engine internals, `state.rs`, `hooks.rs`, `config.rs` constant (all spec 01).
- Any dispatch-table change in `main.rs` — the `notify attention|done` subcommand still routes to `hooks::notify`.
- Docs (spec 03).

## Steps

### 1. `src/main.rs`

- Add `mod notify;` to the module list (keep alphabetical-ish grouping with the others).
- Update the `notify` doc-comment line (`src/main.rs:9`) to describe it as stamping pane state (dispatch now lives in the sidebar). No change to the dispatch `match`.

### 2. `src/tui.rs`

- Add `use crate::notify::Notifier;` (and `use crate::config;` if not already in scope for the constant).
- Add a parser next to `parse_refresh`:
  ```rust
  /// Parse the done-coalesce window (seconds, fractional ok). Falls back to the default.
  fn parse_window(s: &str) -> Duration {
      s.trim()
          .parse::<f64>()
          .ok()
          .filter(|v| v.is_finite() && *v > 0.0)
          .map(Duration::from_secs_f64)
          .unwrap_or_else(|| Duration::from_secs_f64(config::NOTIFY_WINDOW_DEFAULT_SECS))
  }
  ```
- In `run()`, read the option and pass it to `App::new`:
  ```rust
  let window = parse_window(&tmux::show_option("@agent_monitor_notify_window", "15"));
  let app_result = App::new(refresh, icons, window).run(guard.terminal());
  ```
- `App` gains `notifier: Notifier`. `App::new(refresh, icons, window)` builds `notifier: Notifier::new(window)`.
- In `App::run`, after the initial `self.refresh_data()` and before the loop, call `self.notifier.seed(&self.rows);`.
- Add a helper `fn refresh_and_notify(&mut self) { self.refresh_data(); self.notifier.on_tick(&self.rows, Instant::now()); }`.
- Replace the two refresh call sites that should notify:
  - the `r`/`R` key branch: `KeyCode::Char('r') | KeyCode::Char('R') => self.refresh_and_notify(),`
  - the tick branch (`if last_tick.elapsed() >= self.refresh { self.refresh_and_notify(); last_tick = Instant::now(); }`).
- Leave the startup `refresh_data()` + `seed` path as plain `refresh_data` (no `on_tick`). Leave `j`/`k`/Enter/`q` unchanged.

## Acceptance criteria

- `cargo build` and `cargo test` pass with no new warnings.
- `App::new` takes the window `Duration` and constructs a `Notifier`; the TUI seeds exactly once at startup and never notifies on startup.
- `on_tick` is invoked on every tick and on the `r`/`R` key, and NOT on `j`/`k`/Enter navigation.
- A `parse_window` unit test exists covering a fractional value, an integer, and the fallback for bad/empty/non-positive input (mirroring `parse_refresh_fractional_and_fallback`).
- `main.rs` has `mod notify;` and the `notify attention|done` subcommand still dispatches to `hooks::notify`.

## Dependencies

Spec 01 (notifier-engine) must merge first — this spec calls `Notifier::new/seed/on_tick` and `config::NOTIFY_WINDOW_DEFAULT_SECS`.
