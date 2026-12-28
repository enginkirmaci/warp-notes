# Implementation Plan: Audit fixes in the recommended order

Source: the audit report and its recommended three-package order (2026-12-16),
after the legacy-layout migration was removed on 2026-12-17. The migration
item is no longer in scope; everything else follows the same order.

## Overview

Work through the verified audit findings from the highest risk down:
data-safety fixes first, then interaction/state bugs, then consistency,
performance and accessibility. Each fix carries a regression test or a probe
where the behavior is testable, and each package ends with the full gate.

## Architecture Decisions

- Keep the existing surfaces and contracts; these are corrections, not new
  architecture.
- A recovery file is the only copy of an unsaved buffer once Trash moves the
  note: parking returns success/failure, Trash aborts before touching the
  store when parking fails, and buffers leave `dirty` only after the Trash
  succeeds.
- URL handling compares what the browser sees: strip ASCII tab/CR/LF before
  scheme detection and refuse a colon-bearing head that is not a valid scheme.
- Containment resolves the deepest existing ancestor of a target, so a
  symlinked store root works and a symlinked ancestor inside the store cannot
  escape it.
- Restore collisions try every ` (restored N)` name; Undo reopens the path
  that `restore_entry` actually returned, not the old path.
- A `--store` directory is remembered only when it existed before launch
  created it.
- The find bar recomputes ranges without moving the editor selection when the
  document changes under it; explicit query changes still select the first
  hit.
- The chip row is its own keyboard pane; tree verbs never act on a cursor the
  drawn scope does not contain.
- While a modal overlay owns the screen, the root handler does not run global
  chords; the toast layer paints above a modal card's scrim but stays below a
  popover menu.
- Search clears its hits when the term changes and programmatic clears bump
  the generation, so an in-flight walk can never repopulate a cleared field.
- New-tab opens through quick open and search use the same pin-drop/tree-reveal
  path as a single open.
- The pinned list reads a cached path→item map and membership set instead of
  per-frame stats and tree walks; scope changes use the background walk.
- Closed tabs are cleared on store switch; rename/move rewrites history and
  closed tabs and refreshes open backlinks.
- Search results use a scroll handle so arrow selection stays on screen, and
  the row action buttons expose an accessibility action.

## Task List

### Phase 1: Data safety
- [x] Task 1: Park every Trash-bound buffer before the move; make parking
  failure abort and keep dirty buffers; park on quit-flush write failures;
  length-bound recovery filenames.
- [x] Task 2: Reopen the actually restored path on Undo; loop folder restore
  suffixes.
- [x] Task 3: Strip control characters in export URLs; canonicalize the
  deepest existing ancestor for containment; remember `--store` only if it
  existed before launch.
- [x] Checkpoint 1: fmt, clippy, full tests, new probes.

### Phase 2: Interaction and state
- [x] Task 4: Find bar recompute no longer steals the editor selection.
- [x] Task 5: Tag chip row never falls through to tree verbs; cursor must be
  in the drawn scope before a verb; filter refresh prunes it.
- [x] Task 6: Empty whole-store window offers the create controls again.
- [x] Task 7: Focus stays on a rendered surface after section/list/tab/last
  modal changes; Ctrl+Shift+E reveals a hidden list.
- [x] Task 8: Modal overlays gate global chords; toasts render above a modal
  card's scrim but below popover menus; Escape closes a lingering search popup.
- [x] Task 9: Search clears stale hits and cancels in-flight walks on every
  clear; new-tab opens drop an outside pin; scope chip resets on pin drop.
- [x] Checkpoint 2: full gate and interaction probes.

### Phase 3: Consistency, performance, accessibility
- [x] Task 10: Store switch clears closed tabs; rename/move rewrites history
  and closed tabs and refreshes backlinks.
- [x] Task 11: Pinned rows use cached membership/item maps; no per-frame stats
  or tree walks; scope changes use the background walk.
- [x] Task 12: Full search results scroll with the keyboard; row action
  buttons expose an accessibility action; symlinked note cap and search cap
  false-positive corrected; reduce-motion copy completed.
- [x] Checkpoint 3: full gate, grep, final live smoke.

### Follow-up
- [x] Task 13: Shift+F10 row menus in the tree and pinned list anchor to the
  cursor row's bottom-left; pointer-opened menus keep the pointer position
  (`tasks/todo.md` Task 13; probes
  `shift_f10_opens_the_cursor_rows_actions` and
  `shift_f10_opens_the_row_menu_in_the_pinned_scope` in
  `tests/notes_probe.rs`).

## Risks and Mitigations

| Risk | Impact | Mitigation |
|------|--------|------------|
| Changing focus/key routing regresses keyboard tests | Medium | Run the probe suite after each task; keep existing chords and fallbacks and add tests for the changed paths |
| Parking before Trash creates duplicate recovery copies on a failed Trash | Low | Duplicates are harmless; dirty/conflict state is left exactly as before on failure |
| Async tree walk changes first-frame timing | Medium | Keep the initial load synchronous where tests expect it; only convert scope-change paths |
| Search clearing changes pending UI | Medium | Show a searching state instead of stale rows, and use asynchronous probes with parked execution |
| Accessibility action changes click handling | Medium | Preserve pointer behavior and anchor via pointer position where available |

## Open Questions

None blocking. The rename/move destination race was not in the recommended
package summary and stays listed as the remaining audit finding. The
Shift+F10 menu anchoring was completed afterward as Task 13 in the Task List
above: keyboard-opened row menus now use the cursor row's bounds, while
pointer-opened menus keep the pointer position.
