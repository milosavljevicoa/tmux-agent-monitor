---
status: done
completed: 2026-11-29
---

# Spec 01 — Data layer: per-pane subagent append-log + Row.subagents

## Goal
Add a race-safe per-pane append-only file that records subagent spawns and completions, reconcile it at read time so only CURRENTLY-RUNNING subagents are returned, and surface those on each `collect::Row` for the TUI to render.

## Context

Read these first:
- `src/state.rs` — the per-pane state module. You will add the subagent append-log functions here, next to the existing `state_file`, `pane_num`, `gc`, `load`/`save` helpers and their tests. Reuse the existing `pane_num(pane_id) -> &str` (strips a leading `%`, bash `${1#%}`) and `state_dir()` (honors the `CM_STATE_DIR` override, creates the dir best-effort).
- `src/collect.rs` — the single read-only data source. You will add a field to the `Row` struct and populate it in `collect()`. Its test module constructs `Row { .. }` literals and relies on `Row` deriving `PartialEq, Eq`.

### Why a separate append-only file (not a field in pane-<id>.json)
Parallel Task spawns fire multiple `PreToolUse` hooks nearly simultaneously, and completions fire `PostToolUse` hooks the same way. A load-modify-save into the JSON `PaneState` would lose records in that race. A single-line `O_APPEND` write is atomic on POSIX local filesystems, so concurrent spawns and completions are race-safe. We NEVER rewrite the file in place: a completion is recorded by APPENDING a `done` line, and the "which subagents are still running" subtraction happens at READ time. Keep the subagent log a SEPARATE file from the JSON state — do NOT add a `Vec` to `PaneState`.

### Shared contracts (specs 02 and 03 depend on these exact names/shapes — keep them stable)
- **Subagents file path:** `<state_dir>/pane-<num>.subagents`, where `<num>` is `pane_num(pane_id)` (leading `%` stripped) — mirrors `state_file()` which produces `pane-<num>.json`.
- **Record line format:** one line per event.
  - Start (spawn): `"start\t<id>\t<kind>\t<desc>\n"`
  - Done (completion): `"done\t<id>\n"`
  - `id`, `kind`, `desc` are each sanitized before writing: replace every `\r`, `\n`, `\t` with a space, then trim surrounding whitespace. This guarantees one event is always exactly one line and the tab split is unambiguous.
  - `id` is the Claude hook `tool_use_id` that correlates a spawn with its completion.
- **Function signatures (public in `state.rs`):**
  - `fn subagents_file(pane_id: &str) -> PathBuf`
  - `fn append_subagent(pane_id: &str, id: &str, kind: &str, desc: &str)` — records a spawn (a `start` line). Best-effort, no-op on any error.
  - `fn complete_subagent(pane_id: &str, id: &str)` — records a completion (a `done` line). Best-effort, no-op on any error.
  - `fn load_subagents(pane_id: &str) -> Vec<(String, String)>` — running subagents only: starts minus dones, in spawn (file) order.
  - `fn clear_subagents(pane_id: &str)` — best-effort remove.
- **Row field:** `pub subagents: Vec<(String, String)>` on `collect::Row` — `(subagent_type, description)` pairs for the CURRENTLY-RUNNING subagents, in the order they were spawned (file order).

## Out of scope
- `hooks.rs` `run_subagent` / `run_subagent_done` / clear-on-turn (spec 02 calls `append_subagent` / `complete_subagent` / `clear_subagents`).
- The installer matcher change, `main.rs` dispatch (spec 02).
- `tui.rs` bullet rendering (spec 03 consumes `Row.subagents`).
- `to_tsv()` — it must stay the documented 8 columns; do NOT add subagents to it.
- Docs (owned by specs 02 and 03).

## Steps

1. **`state.rs` — path + append (start) + complete (done) + load + clear.**
   - `subagents_file(pane_id)` → `state_dir().join(format!("pane-{}.subagents", pane_num(pane_id)))`.
   - `append_subagent(pane_id, id, kind, desc)`:
     - Sanitize each of `id`, `kind`, `desc`: replace `'\r'`, `'\n'`, `'\t'` with `' '`, then `trim()`.
     - Open the file with `OpenOptions::new().create(true).append(true).open(path)` and write one line `"start\t{id}\t{kind}\t{desc}\n"`.
     - Entirely best-effort: on any I/O error, no-op (do not panic, do not propagate).
   - `complete_subagent(pane_id, id)`:
     - Sanitize `id` the same way.
     - Append one line `"done\t{id}\n"` the same best-effort append-only way.
   - `load_subagents(pane_id)` → read the file; parse each non-empty line by splitting on `'\t'`:
     - A `start` line (`splitn(4, '\t')` → `["start", id, kind, desc]`) contributes a running candidate `(id, kind, desc)` in file order. A missing `desc` field → `""`.
     - A `done` line (`["done", id]`) adds `id` to a completed set.
     - Any other/unrecognized tag → ignore.
     - Return, in spawn order, `(kind, desc)` for every `start` whose `id` is NOT in the completed set.
     - Missing or unreadable file → empty vec.
   - `clear_subagents(pane_id)` → `let _ = fs::remove_file(subagents_file(pane_id));` (best-effort).

2. **`state.rs` — extend `gc`.** The existing `gc(live_ids)` loop strips the `"pane-"` prefix and the `".json"` suffix, then deletes files whose id is not live. Extend it to recognize BOTH `".json"` and `".subagents"` suffixes and apply the SAME liveness check, so a dead pane's `.subagents` file is deleted too (otherwise it leaks after the pane dies). Keep the existing `.json` behavior intact.

3. **`collect.rs` — `Row` field + population.**
   - Add `pub subagents: Vec<(String, String)>` to `struct Row`. It still derives `Debug, Clone, PartialEq, Eq` (a `Vec<(String, String)>` satisfies all four).
   - In `collect()`, at the single `Row { .. }` construction site, set `subagents: state::load_subagents(pid)` (the `pid` already in scope there).
   - Leave `to_tsv()` UNCHANGED — the `collect` subcommand's 8-column TSV must not change.
   - Update every `Row { .. }` literal in the `collect.rs` test module to include `subagents: Vec::new()` (or `vec![]`) so they still compile. (The existing precedence tests don't build `Row`s; check for any that do and the shared helpers.)

4. **Unit tests (in `state.rs`'s test module, reusing the `with_temp_dir()` / `ENV_LOCK` harness).**
   - start-then-load round-trip: `append_subagent("%1", "t1", "code-reviewer", "review auth")` then `load_subagents("%1")` returns `[("code-reviewer".into(), "review auth".into())]`.
   - start then matching done loads empty: after `append_subagent("%1", "t1", "code-reviewer", "review auth")` and `complete_subagent("%1", "t1")`, `load_subagents("%1")` is empty (the subagent finished).
   - a done for a DIFFERENT id leaves the start visible: start id `"t1"`, `complete_subagent("%1", "t2")` → the `t1` entry is still returned.
   - two sequential starts accumulate two running entries in spawn order.
   - sanitize collapses newlines/tabs: a `kind`/`desc` containing `\n` and `\t` still yields exactly ONE `start` line, with the embedded control chars turned into spaces (one spawn = one line).
   - a start with an empty `desc` loads as `(kind, "")`.
   - `clear_subagents` removes the file: after clear, `load_subagents` is empty and `subagents_file(...)` does not exist.
   - `load_subagents` of a missing file is empty.
   - `gc` deletes a dead pane's `.subagents` but keeps a live pane's `.subagents`: create `pane-1.subagents` and `pane-2.subagents`, `gc(&["%1"])`, assert `pane-1.subagents` kept and `pane-2.subagents` gone. (The existing `.json` gc test stays green.)

## Acceptance criteria
- `cargo build` and `cargo test` pass.
- `append_subagent` and `complete_subagent` use `create(true).append(true)` (append mode, not truncate) and are best-effort (no panic on a bad path). The file is NEVER rewritten in place.
- After one `append_subagent`, the file holds exactly one `"start\tid\tkind\tdesc\n"` line even when `id`/`kind`/`desc` contained `\n`/`\t`/`\r`.
- `load_subagents` returns only RUNNING subagents: a `start` whose `id` has a matching `done` is omitted; an unmatched `start` is returned; order is spawn/file order; missing file → empty vec; a `start` with no `desc` → `(kind, "")`.
- `clear_subagents` removes the file; `gc` removes a dead pane's `.subagents` and keeps a live one's, while still removing dead `.json` and keeping live `.json`.
- `Row` has a `subagents: Vec<(String, String)>` field populated from `state::load_subagents(pid)`; `to_tsv()` output is byte-for-byte unchanged (still 8 tab-separated columns).

## Dependencies
None.
