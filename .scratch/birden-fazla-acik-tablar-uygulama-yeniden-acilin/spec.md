# Persist and restore open tabs across app restarts

**Risk:** medium — replaces an explicitly documented contract ("tabs are per window and not persisted", roadmap D1) in a shared `UiPrefs` file that multiple windows overwrite last-writer-wins; caught by `UiPrefs` unit tests, headless relaunch probes in `tests/notes_probe.rs`, and the flow's version/fmt/clippy/test gates.

## Problem

The user reports (Turkish): "birden fazla acik tablar uygulama yeniden açılınca korunmuyor, sadece bir tanesi geliyor" — when several tabs are open and the application is reopened, the open tabs are not preserved; only one comes back.

## Today

- `NotesPage` keeps its strip in `open_tabs: Vec<OpenTab>` with `active_tab: usize` (`src/ui/notes.rs`); `OpenTab` lives in `src/ui/notes/titlebar/types.rs`.
- `UiPrefs` (`src/ui_prefs.rs`, stored in `<config_dir>/settings.json`) persists only `open_note: Option<String>` (store-relative), never the tab list. `AGENTS.md` explicitly documents tabs as per-window and not persisted.
- `NotesPage::new` (`src/ui/notes.rs`) opens `launch.open_note` when `--note` was given, otherwise falls back to opening only `prefs.open_note`. On relaunch every other tab is lost.
- `open_tabs` is mutated in `open_note_inner`, `remove_tab`, `after_path_change` (`src/ui/notes/tabs.rs`), `apply_store_path` (`src/ui/notes/store.rs`), and `trash_path` (`src/ui/notes/trash.rs`). `remember_open_state` and `activate_tab`/`load_active_tab` already keep `prefs.open_note` pointed at the active tab's path.

## Change

Persist the open tab strip in `UiPrefs` and restore it on startup, reusing the existing `UiPrefs` save-on-change and store-relative path conventions:

1. **`UiPrefs` (`src/ui_prefs.rs`)**: add `pub open_tabs: Vec<String>` (store-relative paths, serde default `[]` so older settings files still load). Normalize in `normalized()` with `normalize_relative_list` (trim, `\`→`/`, reject absolute/`..`/empty, dedupe) with a hand-edit cap of 50 (`MAX_OPEN_TABS_PREF` or const in `ui_prefs.rs`). Keep `open_note` as the single source of which tab is active — no second active-index field to disagree with it.
2. **Stay in sync on every strip mutation**: add one helper on `NotesPage` (e.g. `sync_open_tabs_pref(&mut self)` in `src/ui/notes/tabs.rs`) that writes `store_relative(&self.store_root, &tab.path)` for `self.open_tabs` into `self.prefs.open_tabs`. Call it and `prefs.save()` after `open_tabs` changes in:
   - `open_note_inner` (new/reuse/preview paths — note: `remember_open_state` saves prefs before the caller returns, so sync `prefs.open_tabs` and save once more or before the final save),
   - `remove_tab` (and therefore `close_tab`, `close_other_tabs`, `close_tabs_to_the_right`; `clear_active_note` leaves `open_tabs` empty and `open_note` `None`),
   - `after_path_change` after `tab.path = rewrite_path(...)` (also rewrites persisted paths on rename/move),
   - `trash_path` (`src/ui/notes/trash.rs`) after `open_tabs.retain(...)` and its active-tab fixup,
   - `apply_store_path` (`src/ui/notes/store.rs`) alongside `self.prefs.open_note = None` / `self.open_tabs.clear()`.
3. **Restore on startup (`NotesPage::new` in `src/ui/notes.rs`, helper in `tabs.rs`)**:
   - Restore the saved strip only when the launch does not name an explicit note or repo pin: `launch.open_note.is_none() && launch.repo_scope.is_none()` (bare launches and `--root` whole-store launches). This preserves the `AGENTS.md` contract that `--note` and `--repo` launches never adopt another window's stale tab set; `--note` still opens only its note and `--repo` keeps its current `prefs.open_note` fallback.
   - Filter `prefs.open_tabs` through `notes_core::resolve_note_in_store(&page.store_root, ...)` and `path.is_file()`, skipping missing, deleted, or escaping entries. Read surviving notes with `notes_core::read_with_meta` to build non-preview `OpenTab` values (`preview: false`, `caret: 0`) directly — not N calls to `open_note_inner`, which would reload the editor N times and pollute `recent`/history.
   - Set `self.open_tabs`, choose `active_tab` as the position of `prefs.open_note` among the restored paths (fallback: last restored tab), prune and save `prefs.open_tabs` if entries were dropped, `expand_to` the active path, and load once via `load_active_tab(window, cx)`. If no saved tabs survive, fall back to the existing `prefs.open_note` single-note branch.
   - Restored tabs read content from disk (like `reopen_closed_tab`); persisting unsaved buffers of background tabs is out of scope.
4. **Docs and stale comments**: update the "Tabs are per window and not persisted" bullet in `AGENTS.md` and the `closed_tabs`/D1 comment in `src/ui/notes.rs` to state that open tabs and the active note persist (per store, last-writer-wins in the shared settings file, closed-tab stack still per window). Mention in `README.md`'s Tabs bullet that open tabs reopen on launch.

Two designs were considered for the active tab: a separate `active_tab_index` pref vs. reusing `prefs.open_note`. Reusing `prefs.open_note` is chosen because every activation, close, and load already maintains it, and a hand-edited or stale index cannot point past the tab list.

Multi-instance note: `UiPrefs` is one shared file and already uses last-writer-wins for `open_note`, `recent`, and `window_box`. Open tabs follow the same rule; per-window session files are out of scope.

## Acceptance criteria

1. `UiPrefs` round-trips `open_tabs`; JSON without `open_tabs` loads as `[]`, and `normalized()` strips absolute/`..`/empty entries, converts `\` to `/`, dedupes, and caps at 50.
2. A probe that opens notes in three tabs (mixed kept/preview or via Ctrl+Enter), switches the active tab to a non-first tab, and opens a new `NotesPage` with the same store and no `--note`/`--repo` sees all three tab paths in the same order (`tab_paths_for_probe`) and the same active note (`open_note_path` / `active_tab_for_probe`).
3. Closing a tab (including closing a non-active tab) or trashed tab removal updates the next launch's restored strip: a closed tab does not reappear on relaunch, and closing the last tab leaves no restored note.
4. On relaunch, saved tab paths whose files were deleted (or outside the store) are skipped; if `prefs.open_note` names a surviving tab it is active, otherwise the last surviving tab is active, and when none survive the launch opens no stale note.
5. Renaming or moving a folder containing open tab paths rewrites their persisted paths so relaunch restores the renamed/moved tabs.
6. Launches with `launch.open_note: Some(_)` (`--note`) open only the requested note rather than the persisted tab set; `apply_store_path` switching to a different store clears the persisted tab list so the old store's tabs do not leak into the new store or back into the old store from that window.
7. `AGENTS.md` no longer states that open tabs are never persisted, and `cargo test --locked`, `cargo fmt --all --check`, and `cargo clippy --locked --all-targets -- -D warnings` pass.

## Tasks

All slices mutate the same tab state and need the same `tests/notes_probe.rs` relaunch scenarios and `src/ui/notes/tabs.rs` helpers, so splitting them would chain tasks on shared files and defer a testable slice. There are no parallel branches; the plan is one size-M tracer-bullet task.

| # | Task | Size | Blocked by | Done when |
| --- | --- | --- | --- | --- |
| 01 | Persist open tab strip and restore it on relaunch | M | — | `UiPrefs` unit tests plus new and existing relaunch/tab probes in `tests/notes_probe.rs` pass under `cargo test --locked` (with `version.py check`, `cargo fmt --all --check`, and `clippy` clean) |

## Out of scope

- Per-window session files or per-window tab memory across simultaneous multi-instance windows (shared `UiPrefs` last-writer-wins stays).
- Restoring unsaved dirty text of non-active tabs, undo stacks, pixel scroll offsets, or closed-tab `Ctrl+Shift+T` history across restarts.
- Persisting tabs across different stores than the restored `store_root`, or changing the `--note` / `--repo` launch contracts.

## Open questions

None.
