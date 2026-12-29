---
session: session-3c52b9ff-56ea-4497-9889-b7063f31f0e7
harness: dsh
agent: warp-flow-warp-notes-feature-flow-9261ac
step: code
task: 01
attempt: 1
round: 1
status: done
updated: 2026-12-29T06:11:32Z
---
# Session: code

Implemented task 01 and committed it on the task branch as `1de15e1` (`Persist and restore the open tab strip on relaunch`), using `WARP_VERSION_SKIP=1` so the version stays for the flow's bump gate.

### What changed
- **`src/ui_prefs.rs`**: Added `open_tabs: Vec<String>` (`#[serde(default)]`, default empty), normalized via `normalize_relative_list` with a cap of 50. Extended round-trip/missing-field tests and added a focused normalization/dedupe/cap test.
- **`src/ui/notes/tabs.rs`**: Added `sync_open_tabs_pref` and `restore_open_tabs`. The preference is synced on `open_note_inner` (both new/replaced and already-open branches), `remove_tab`, `after_path_change`, and `trash_path`. Restore only builds non-preview tabs from readable files resolved inside the store, activates the saved `open_note` (or last surviving tab), prunes dropped entries, and loads the active tab once.
- **`src/ui/notes.rs`**: Restores the saved strip on bare/`--root` launches (`launch.open_note.is_none() && launch.repo_scope.is_none()`); if none survive it falls back to the existing `open_note` branch. Updated `open_tabs`/`closed_tabs` doc comments.
- **`src/ui/notes/store.rs`** & **`src/ui/notes/trash.rs`**: Clear or sync `prefs.open_tabs` on store switch and Trash removal.
- **`src/ui/notes/probe.rs`**: Added `apply_store_path_for_probe` so the store-switch clearing behavior can be verified headlessly.
- **`AGENTS.md`**, **`README.md`**: Updated the tab-persistence contract while noting `closed_tabs` / `Ctrl+Shift+T` stays per window and unpersisted.

### Criterion-to-test coverage
- **AC1 (`UiPrefs` round-trip/default/normalize/dedupe/cap 50)**: `prefs_round_trip_and_default_through_missing_fields`, `open_tabs_list_normalizes_dedupes_and_caps_at_fifty`.
- **AC2 (three mixed preview/kept tabs restore in order with active tab 1, non-previews; `--root` too)**: `open_tabs_survive_a_relaunch`.
- **AC3 (closed non-active, trashed, and last remaining tabs stay closed)**: `closed_and_trashed_tabs_stay_closed_after_relaunch`.
- **AC4 (deleted/escaping paths skipped, last-surviving fallback, pruned prefs, nothing stale opens when none survive)**: `relaunch_skips_missing_saved_tabs_and_falls_back_sensibly`.
- **AC5 (rename rewrites persisted tab paths)**: `renaming_an_open_tab_updates_the_saved_tab_strip` (via `rename_through_prompt_for_probe` → `after_path_change`, the same path folder moves take).
- **AC6 (`--note` opens only its note, `--repo` keeps single-note fallback, `apply_store_path` clears saved tabs)**: `note_launch_does_not_restore_saved_tab_set`.

### Checks run
- `cargo test --locked --lib ui_prefs` — 7 passed.
- `cargo test --locked --test notes_probe -- tab renaming_an_open_tab a_relaunch_restores_the_arranged_ui` — 27 passed (includes all four required new probes, existing tab probes, and `a_relaunch_restores_the_arranged_ui`).
- `cargo fmt --all --check` and `cargo clippy --locked --all-targets -- -D warnings` — clean.
- `python3 scripts/version.py check` — clean. The full `cargo test --locked` gate is left to the flow's gate step per the code skill.

**Reviewer first look**: `restore_open_tabs` in `src/ui/notes/tabs.rs` and its `else if` wiring in `src/ui/notes.rs` — specifically the prune-and-fallback behavior when no saved tabs survive and the single `load_active_tab` call that persists the pruned strip and active `open_note`.
