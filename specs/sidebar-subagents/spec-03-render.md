---
status: done
completed: 2026-11-29
---

# Spec 03 — Render: subagent bullets in the sidebar + docs

## Goal
Render each `Row.subagents` entry (the parent's currently-running subagents) as a non-selectable indented bullet `• <kind> — <desc>` directly under its parent agent row in the always-on sidebar, and document it.

## Context

Read these first:
- `src/tui.rs` — the ratatui sidebar. The relevant parts:
  - `draw_list(&self, f, area, cols, wide, show_agent)` builds a `Vec<ListItem>`. It already inserts a NON-selectable bold session-header `ListItem` whenever the session changes — bullets follow that exact pattern (extra `ListItem`s that are NOT in `self.rows`).
  - `row_line(&self, row, i, cols, wide, show_agent) -> Line` builds the pane row itself. Leave it unchanged except that `draw_list` now emits bullets AFTER it.
  - `trunc(s, w) -> String` — clips to `w` display columns with a `…` ellipsis. Reuse it for the bullet width.
  - Selection math — `sel`, `move_up`, `move_down`, `clamp_sel`, `jump_selected` — is indexed over `self.rows`. It must stay UNCHANGED: bullets are decoration, so they never shift selection and `Enter` still jumps to the parent pane.
  - `Color::Magenta` is the existing agent-name color; `Modifier::DIM` is the existing dim style for titles.
- `docs/sidebar.md` — add a one-line note that subagents appear as indented bullets under their parent agent row.
- Spec 01 (`specs/sidebar-subagents/spec-01-data-layer.md`) — defines `Row.subagents: Vec<(String, String)>` (pairs of `(subagent_type, description)` for the CURRENTLY-RUNNING subagents, in spawn order; finished subagents are already filtered out by `load_subagents`), which this spec renders. This spec MUST be implemented after spec 01 is merged.

### Design decisions that bind this spec
- Show BOTH `subagent_type` and `description`: `• code-reviewer — review the auth module`. A narrow sidebar truncates via the existing `trunc()` ellipsis.
- Bullets are non-selectable decoration — exactly like the bold session headers: extra `ListItem`s not present in `self.rows`. Do NOT add them to `self.rows` and do NOT touch selection/navigation.
- Style: the bullet + kind in magenta (`Color::Magenta`, matching the agent color); the ` — <desc>` part dim (`Modifier::DIM`).
- Indent so bullets sit under the parent's text — a small FIXED indent is fine (the pane rows start with a leading space + 2-col marker; an indent of a few spaces reads as nested).

## Out of scope
- `state.rs`, `collect.rs`, the `Row` field itself (spec 01).
- `hooks.rs`, the installer, `main.rs`, `docs/claude-hooks.md` (spec 02).
- Any change to `row_line`, selection math, or jump behavior beyond emitting bullets after each row.

## Steps

1. **`tui.rs` — a bullet helper.** Add a small helper, e.g. `fn subagent_line(kind: &str, desc: &str, cols: usize) -> Line<'static>` (free function or method — match the file's style). It builds a `Line` with:
   - a fixed indent (leading spaces),
   - a `•` bullet + the `kind` styled `Color::Magenta`,
   - ` — <desc>` styled `Modifier::DIM`,
   - the whole visible text clipped to the sidebar width with `trunc(...)` so a narrow sidebar clips the description with an ellipsis. (Compute the truncation against `cols` minus the indent, consistent with how `row_line` budgets width.)

2. **`tui.rs` — emit bullets in `draw_list`.** In the `for (i, row) in self.rows.iter().enumerate()` loop, AFTER `items.push(ListItem::new(self.row_line(...)))`, push one additional `ListItem::new(subagent_line(kind, desc, cols))` per `(kind, desc)` in `row.subagents`, in order. Do not change the session-header insertion, `self.rows`, or `prev_session` handling.

3. **Leave navigation untouched.** Confirm `sel`, `move_up`, `move_down`, `clamp_sel`, and `jump_selected` still index `self.rows` only. No change needed — just verify bullets did not leak into any of them.

4. **`docs/sidebar.md`.** Add a short note (e.g. under the layout/overview area) that when a top-level agent spawns subagents, the ones currently running appear as indented, non-selectable bullets (`• <type> — <description>`) under that agent's row; each disappears when it finishes, and the whole list is cleared on the agent's next turn.

5. **Tests.** The `subagent_line` helper is pure-ish (string → `Line`); if practical, add a small test that it truncates a long description (reuse the `trunc` behavior already tested) and includes the bullet + kind. Rendering of the `List` itself is covered by manual verification (consistent with the existing TUI tests, which unit-test parsing/`trunc` rather than full draws). Do not over-invest in render tests.

## Acceptance criteria
- `cargo build` and `cargo test` pass.
- For a `Row` with `subagents == [("code-reviewer", "review the auth module")]` (one running subagent), the sidebar renders the pane row followed by one indented bullet line `• code-reviewer — review the auth module`, with the bullet/kind in magenta and the ` — desc` dim.
- A long description is clipped with a `…` ellipsis in a narrow sidebar via `trunc`.
- Bullets are non-selectable: `j`/`k` move only between pane rows (the `self.rows` entries), and `Enter` jumps to the parent pane — selection math is unchanged.
- `docs/sidebar.md` notes the indented-bullet subagent rendering.

## Dependencies
Spec 01 (consumes `Row.subagents`).
