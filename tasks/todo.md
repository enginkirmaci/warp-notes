# Task List: Audit fixes in the recommended order

Plan: [plan.md](plan.md)

## Task 1: Recovery park failure and ordering

**Description:** `park_recovery` returns success/failure; `park_scope` parks all
Trash-bound dirty buffers and returns the parked list without dropping state;
`trash_path` parks before `trash_entry`, aborts on failure, and drops the
buffers only after the Trash succeeds. Quit flush parks on failed writes.
Recovery filenames are bounded to fit NAME_MAX.

**Acceptance criteria:**
- [x] A recovery write failure leaves the buffer in `dirty` and aborts Trash before `trash_entry`.
- [x] Dirty buffers under a trashed path are parked before the move, and removed after success.
- [x] Quit flush parks a buffer whose write failed instead of only warning.
- [x] A 235-byte note filename still parks under a valid recovery name.

**Verification:** `cargo test --locked`, new unit/probe coverage.

## Task 2: Restore target and folder suffix

**Description:** Undo reopens the path `restore_entry` returned (mapping a
folder's old child path under the restored root). Folder restores iterate
`(restored)`, `(restored 2)`, ... until a free name.

**Acceptance criteria:**
- [x] Undo with a live note at the old path opens the restored copy.
- [x] A second folder restore finds the next free suffix instead of failing.

**Verification:** `cargo test --locked`, new probes/unit tests.

## Task 3: Export URL, symlink containment, `--store` memory

**Description:** `safe_href` strips ASCII tab/CR/LF and rejects colon-bearing
heads that are not valid schemes. `ensure_under_root` canonicalizes the deepest
existing ancestor and compares it to the canonical root. `NotesPage::new`
records the pre-launch existence of `--store` before creating it.

**Acceptance criteria:**
- [x] `<java\tscript://...>` exports without a live anchor; valid URLs still pass.
- [x] A symlinked store root accepts rename/create; a symlinked ancestor out of the store is refused.
- [x] A mistyped `--store` is not written to prefs.

**Verification:** `cargo test --locked`, unit/probe tests.

## Checkpoint 1
- [x] fmt, clippy, full tests pass

## Task 4: Find recompute and selection

**Description:** Separate scanning from selecting: revision-driven recompute
updates hits/count without moving the editor selection; explicit query changes
still select the first hit.

**Acceptance criteria:**
- [x] Typing in the editor while the find bar is open leaves the caret where typed.
- [x] Changing the find query still selects the first match.

**Verification:** find probes.

## Task 5: Tag chip and hidden cursor safety

**Description:** The tag chip key handler stops tree verbs from firing;
`handle_tree_key` ignores tree actions while the chip row has focus; cursor
verbs require the cursor to be in the drawn scope; opening a hidden note does
not move the cursor to it; tag refresh prunes a hidden cursor.

**Acceptance criteria:**
- [x] Delete/F2/Ctrl+D on the chip row neither trashes nor renames anything.
- [x] A note opened outside the active tag filter cannot be trashed via the tree cursor.

**Verification:** probes.

## Task 6: Empty-store create controls

**Description:** The whole-store empty state offers the list head `+` and the
empty-state `New note` button like the repo-scoped state.

**Acceptance criteria:**
- [x] With no repo pin and an empty store, both create controls draw and work.

**Verification:** probe.

## Task 7: Focus retention

**Description:** Focus moves off removed surfaces: last tab close, section
switch (Ctrl+, included), list hide, hidden-list focus targets. Ctrl+Shift+E
reveals a hidden list before focusing it.

**Acceptance criteria:**
- [x] After closing the last tab, keyboard chords still work.
- [x] After Ctrl+, to Settings, Ctrl+, returns to Notes.
- [x] Hiding the list while the tree has focus leaves keyboard input alive.
- [x] Ctrl+Shift+E with the list hidden shows and focuses the list.

**Verification:** probes.

## Task 8: Modal key gate and toast layer

**Description:** While any overlay owns the screen, the root handler does not
run global chords or open the help sheet; toasts paint after all overlay
cards; a lingering search popup closes on Escape from the page.

**Acceptance criteria:**
- [x] Ctrl+N/Ctrl+K while quick open/rename/Trash is up does not open or focus anything behind it and Escape still closes the modal.
- [x] An error raised while a modal is open is drawn above its scrim.
- [x] Escape with a search popup visible and focus elsewhere clears it.

**Verification:** probes.

## Task 9: Search lifecycle and scope consistency

**Description:** A new term clears old hits; a clear helper bumps the
generation and stops the running flag; the UI shows a searching state. New-tab
opens through search/quick open use the anywhere path; dropping the pin resets
`search_all_notes` and reruns an active search.

**Acceptance criteria:**
- [x] Stale hits are not shown/actionable under a new term or after a clear.
- [x] Ctrl+Enter on an out-of-repo hit drops the pin and reveals the tree.
- [x] After the pin is dropped, the scope chip reads All notes and searches the whole store.

**Verification:** probes.

## Checkpoint 2
- [x] fmt, clippy, full tests pass

## Task 10: Closed tabs, history, backlinks

**Description:** Store switch clears `closed_tabs`; reopening checks
containment; rename/move rewrites history (preserving the current index) and
closed tabs and refreshes the Links panel.

**Acceptance criteria:**
- [x] Ctrl+Shift+T after a store switch cannot open a previous store's note.
- [x] Alt+Left after a rename goes to the renamed path, not a dead old path.
- [x] A renamed linking note's backlink row opens the new path.

**Verification:** probes.

## Task 11: Pinned list cache and background tree walks

**Description:** Build a note-path→item map and pinned lookup alongside the
membership set; pinned rows and `is_pinned` read them without per-frame stats
or walks. Scope changes schedule the background walk with a pending guard
instead of a synchronous `load_tree`.

**Acceptance criteria:**
- [x] The counts/render probe still shows zero membership rebuilds and zero note-path walks in a frame; pinned scope does no per-pin DFS/stat.
- [x] Opening an out-of-scope hit or pressing Up does not call `load_tree` synchronously in render.

**Verification:** probe/instrumentation and full tests.

## Task 12: Results scroll, a11y actions, small correctness fixes

**Description:** Full search results track a scroll handle and keep the
selected row visible; row action and note-menu buttons expose an accessibility
action; walkers follow symlinks for the 2 MiB cap; search marks `capped` only
when an unread note exists; reduce-motion copy completed.

**Acceptance criteria:**
- [x] Arrow keys past the visible results keep the selection in view.
- [x] `click_ui`-style accessibility activation opens the row menu/note menu.
- [x] A symlinked large `.md` is capped; exactly 2000 notes plus a non-note folder is not capped.
- [x] Settings copy is a complete sentence.

**Verification:** full gate and targeted probes/unit tests.

## Checkpoint 3
- [x] fmt, clippy, full tests pass
- [x] grep for leftover issue markers is clean

## Task 13: Shift+F10 menu anchored to the cursor row

**Description:** Keyboard-opened row menus in the tree and pinned list anchor
to the cursor row's bottom-left (reconstructed from the list viewport and
scroll offset) instead of the last mouse position. Right-click and row-action
menus keep their pointer position; the pointer is only a pre-layout fallback.

**Acceptance criteria:**
- [x] Shift+F10 on a tree row opens the menu at that row even when the pointer is far away.
- [x] Shift+F10 in the pinned list opens the menu at that pinned row even when the pointer is far away.
- [x] Pointer-opened row menus still open at the pointer.

**Verification:** extended `shift_f10_opens_the_cursor_rows_actions` and
`shift_f10_opens_the_row_menu_in_the_pinned_scope` probes; full gate passes.
