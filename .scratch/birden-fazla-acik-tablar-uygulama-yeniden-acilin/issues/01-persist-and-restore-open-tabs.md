# 01: Persist open tab strip and restore it on relaunch

**Status:** resolved
**Category:** feature
**Blocked by:** None
**Files:**
**Base:** 20835db5cf3a3304c4c9382979b3b6e9c0c1bfa5
**Branch:** agent/01-persist-open-tab-strip-and-restore-it-on-rela
**Merged:** 8808aa2adb753394382f6a2d998cb183a38bd1e1
- src/ui_prefs.rs
- src/ui/notes.rs
- src/ui/notes/tabs.rs
- src/ui/notes/store.rs
- src/ui/notes/trash.rs
- src/ui/notes/probe.rs
- tests/notes_probe.rs
- AGENTS.md
- README.md

## What to build

Make a window's open tabs survive quitting and relaunching `warp-notes`, ending with the active tab the user left focused — not just one note.

1. Add `open_tabs: Vec<String>` to `UiPrefs` (`#[serde(default)]` via the struct's `#[serde(default)]`, default `Vec::new()`), normalized in `normalized()` through `normalize_relative_list` with cap 50. Extend `prefs_round_trip_and_default_through_missing_fields` and `recent_and_pinned_lists_normalize_and_dedupe` (or add a focused unit test) for round-trip, missing-field default, separator normalization, `..`/absolute rejection, dedupe, and cap.
2. Add a `NotesPage` helper in `src/ui/notes/tabs.rs` (e.g. `sync_open_tabs_pref`) that sets `self.prefs.open_tabs` from `self.open_tabs` via `store_relative(&self.store_root, &tab.path)`. Persist (`sync_open_tabs_pref` + `self.prefs.save()`) at every place `open_tabs` changes:
   - end of `open_note_inner` when a tab was opened or replaced (note: the early return when the path is already open may also clear its preview flag or activate it — sync there too if `open_tabs` or `active_tab` changed; `remember_open_state` already updates `prefs.open_note` and saves, so avoid a redundant save where trivially combinable, but never skip persisting the new strip),
   - `remove_tab` for all branches (active and non-active removal),
   - `after_path_change` after rewriting `tab.path` (its existing `self.prefs.save()` then covers the write),
   - `trash_path` in `src/ui/notes/trash.rs` after `open_tabs.retain` and the active-tab index fixup,
   - `apply_store_path` in `src/ui/notes/store.rs` setting `self.prefs.open_tabs = Vec::new()` next to `self.prefs.open_note = None` before its `self.prefs.save()`.
3. Restore in `NotesPage::new` (`src/ui/notes.rs`), via a helper in `tabs.rs` (e.g. `restore_open_tabs(&mut self, window, cx) -> bool`):
   - Run only when `launch.open_note.is_none() && launch.repo_scope.is_none()` (bare and `--root` launches). `launch.open_note` branch and `--repo` fallback stay as they are today.
   - Resolve each relative path in `page.prefs.open_tabs` with `notes_core::resolve_note_in_store(&page.store_root, ...)` and keep only `path.is_file()` results. Build `OpenTab` values directly from `notes_core::read_with_meta` (`preview: false`, `caret: 0`, `conflict: false`), not `open_note_inner`.
   - Pick `active_tab` from `prefs.open_note` matching a restored `tab.path` (compare via `store_relative`), falling back to `open_tabs.len() - 1`.
   - Install `open_tabs` and `active_tab`, write the surviving relative list back to `prefs.open_tabs`, `expand_to` the active path, call `self.load_active_tab(window, cx)` once (it calls `remember_open_state` and `restore_active_tab_caret` and saves `prefs.open_note`), and return `true` (or false when nothing survived so the existing `prefs.open_note` single-note branch runs — also prune `prefs.open_tabs` to `[]` if none survived).
   - If using `open_note_path`/`active_tab_for_probe`/`tab_paths_for_probe` is not enough to assert active-path identity, add a small probe helper (or compare `tab_paths_for_probe()[active_tab_for_probe()]` with `open_note_path()` in tests — prefer existing probes, and only touch `src/ui/notes/probe.rs` if needed).
4. Update the now-stale "Tabs are per window and not persisted" contract in `AGENTS.md`, the D1 comment on `closed_tabs` in `src/ui/notes.rs` (the closed-tab stack itself still stays unpersisted), and the Tabs bullet in `README.md` to say open tabs and the active one come back on relaunch.

## Where it lives

- `src/ui_prefs.rs`: `UiPrefs` struct, `Default for UiPrefs`, `UiPrefs::normalized`, `normalize_relative_list`, unit tests in `mod tests`.
- `src/ui/notes.rs`: `NotesPage::new` (startup open block currently `if let Some(path) = launch.open_note { ... } else if let Some(relative) = page.prefs.open_note.clone() { ... }`, and the `open_tabs`/`closed_tabs` field docs around `open_tabs: Vec<OpenTab>`).
- `src/ui/notes/tabs.rs`: `open_note_inner`, `remember_open_state`, `remove_tab`, `after_path_change`, `load_active_tab`, and new `sync_open_tabs_pref` + `restore_open_tabs` helpers. `OpenTab` fields are in `src/ui/notes/titlebar/types.rs` (read-only reference; do not change its shape).
- `src/ui/notes/store.rs`: `apply_store_path` (clears `self.open_tabs` and `self.prefs.open_note`).
- `src/ui/notes/trash.rs`: `trash_path` (`self.open_tabs.retain(...)` and `active_tab` fixup).
- `tests/notes_probe.rs`: existing tab probes around `tab_paths_for_probe` / `active_tab_for_probe` / `preview_tabs_for_probe` (near the `note-tab-*` click tests and `a_relaunch_restores_the_arranged_ui`), using `temp_home`, `open_page`, `click`, `VisualTestContext`, and `set_prefs_file_for_probe` per `point_prefs_at`. Note existing tests in the file share one prefs file per `temp_home`; close or drop prior window handles before opening a second window in a test if both windows would write to the same prefs file on drop/interaction.

New headless probes to add in `tests/notes_probe.rs`:
- `open_tabs_survive_a_relaunch`: open three notes as tabs (e.g. `note-tab-*` plus `open_note_new_tab` via palette Ctrl+Enter or tab menu — use deterministic UI clicks or public page methods available to the probe), switch active tab to index 1 via `click(cx, "note-tab-1")`, open a fresh `NotesPage` with `open_note: None, repo_scope: None`, assert `tab_paths_for_probe()` equals the three paths in order, `active_tab_for_probe()` is 1, and `open_note_path()` is that tab's path. Also assert restored tabs are not previews (`preview_tabs_for_probe()` all false).
- `closed_and_trashed_tabs_stay_closed_after_relaunch`: open three tabs, close a non-active tab (via `note-tab-close-*` or tab menu Close), relaunch, assert only the remaining two restore. Close the last remaining tab, relaunch, assert `tab_paths_for_probe()` is empty and `open_note_path()` is `None`.
- `relaunch_skips_missing_saved_tabs_and_falls_back_sensibly`: persist tabs including a path whose file is then deleted; relaunch and assert only surviving files are in `tab_paths_for_probe()` and active selection follows `prefs.open_note` (or last surviving when `open_note` is among the deleted).
- `note_launch_does_not_restore_saved_tab_set`: with saved tabs present, launch with `open_note: Some(other_note)` and assert `tab_paths_for_probe()` contains only `other_note`. (Also cover `apply_store_path` clearing persisted tabs if convenient in the same or a separate small test.)

## Done when

- The four new probes above (or equivalent coverage of the same assertions) pass, along with the existing tab and `a_relaunch_restores_the_arranged_ui` probes and `src/ui_prefs.rs` unit tests.
- All of the flow's gates pass from the repo root:
  - `python3 scripts/version.py check`
  - `export PATH="$HOME/.cargo/bin:$PATH"; cargo fmt --all --check`
  - `export PATH="$HOME/.cargo/bin:$PATH"; cargo clippy --locked --all-targets -- -D warnings`
  - `export PATH="$HOME/.cargo/bin:$PATH"; cargo test --locked`
- `AGENTS.md`, `README.md`, and the `closed_tabs` doc comment reflect open-tab persistence (while `closed_tabs` / Ctrl+Shift+T history remains unpersisted).
