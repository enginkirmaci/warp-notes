---
verdict: ready
---

# Review

Branch: agent/01-persist-open-tab-strip-and-restore-it-on-rela
HEAD: 1de15e1373ded3df16c595fa7d955ef7b4b2b1f2

## What I checked

- Round 1 review of `git diff main...HEAD` against `spec.md` (acceptance criteria 1–7) and task `01-persist-and-restore-open-tabs.md` (`Done when`), plus `AGENTS.md` conventions. No earlier `review-NN` artifacts exist.
- `UiPrefs` (`src/ui_prefs.rs`): `open_tabs: Vec<String>` with struct serde default (`[]` on missing key verified by `sparse` test), round-trip assertion, normalization via `normalize_relative_list` with `MAX_OPEN_TABS_PREF = 50`, and unit coverage for `\`→`/`, `..`/absolute/empty rejection, dedupe and cap (`open_tabs_list_normalizes_dedupes_and_caps_at_fifty`).
- Strip sync (`src/ui/notes/tabs.rs`, `store.rs`, `trash.rs`): `sync_open_tabs_pref` is called and saved in `open_note_inner` (both the already-open early return and the new/reuse/preview path riding `remember_open_state`'s save), `remove_tab` (after `clear_active_note`/`load_active_tab` so `open_tabs` and `open_note` are saved together), `after_path_change`, `trash_path` (after `retain` and active-index fixup), and `apply_store_path` (clears `prefs.open_tabs` alongside `open_note`). Verified remaining `sync_active_tab` callers never change an active tab's path to a new one.
- Restore (`src/ui/notes.rs:981-1007`, `tabs.rs:307-365`): gated on `launch.open_note.is_none() && launch.repo_scope.is_none()`, so bare and `--root` launches restore while `--note` and `--repo` keep their existing branches. Uses `resolve_note_in_store`, `is_file()` and `read_with_meta` to build non-preview `OpenTab`s directly (no N editor reloads or `recent` pollution), dedupes resolved paths, picks `prefs.open_note` among survivors else last tab, prunes `prefs.open_tabs` via `sync_open_tabs_pref` + `load_active_tab`→`remember_open_state` save (and clears/saves `open_tabs` when none survive before falling back to the `prefs.open_note` single-note branch).
- Docs/comments: `AGENTS.md` open-tabs bullet, `README.md` Tabs bullet, and `open_tabs`/`closed_tabs` comments in `src/ui/notes.rs` updated; `closed_tabs` explicitly stays unpersisted.
- Tests and gates: the four required relaunch probes plus a rename-persistence probe and `apply_store_path_for_probe` all target the acceptance criteria. Gate evidence in `attempts/` shows `version`, `format`, `lint`, and `test` (`cargo test --locked`) all passed, with the new probes and `a_relaunch_restores_the_arranged_ui` passing in `test-task-01-a1-gate.log`.

No findings; nothing in the task's scope remains unmet.
