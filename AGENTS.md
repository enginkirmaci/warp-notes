# warp-notes — agent instructions

Read [`../warp-suite/AGENTS.md`](../warp-suite/AGENTS.md) first. This file adds
only the app-specific facts. The user-facing description is in
[`README.md`](README.md).

## Shape

One crate, `warp-notes`. `src/lib.rs` is the probe boundary (the probes build
the real `NotesPage`); the binary is a thin bootstrap.

## Launch contract

```text
warp-notes [--store <path>] [--repo <name>] [--root] [--note <path>]
```

- `--store` — the store root, default `~/notes`.
- `--repo` — pin the tree to one repository's folder; the titlebar's up button
  climbs back to the whole store.
- `--root` — open the whole store outright, beating both `--repo` and the
  remembered scope (Warp Station's titlebar sends it).
- `--note` — open that note right away. It must stay inside the store, and a
  relative path may not traverse with `..`.
- Unknown args are ignored so a stale shortcut never blocks the window.
- **Multi-instance is free**: every launch opens its own window, and the window
  outlives Warp Station.

## Store and migrations

- The store is user content and is shared with Warp Station through
  `warpui_kit_platform::notes`; keep the on-disk format compatible. One
  repository per folder under `<store>/projects/`; notes that belong to no repo
  live at the store root.
- `--store` wins and makes that row read-only for the window, but it is also
  written to `UiPrefs.store_path` so the next bare launch reopens it. Only a
  store that exists is remembered: a typo in a shortcut must not repoint every
  later launch.
- Trash lives at `<store>/.warp-notes/trash/`, holds a `path` file and the
  moved `payload`, is skipped by every walker, and purges entries older than 30
  days on launch. **Removal goes through the Trash first.**
- Templates live at `<store>/.warp-notes/templates/*.md` — hidden the same way,
  so no walker lists them as notes. `src/templates.rs` owns the folder, the
  listing and the pure renderer: `{{date}}`, `{{time}}` and `{{title}}` are
  substituted in one left-to-right pass, and `render_template`/`daily_path`
  take the clock's answer as an argument (`today()` is the only `chrono::Local`
  read) so both are unit-tested without waiting for a date.
  "New from template…" opens the create form with the template recorded and
  writes the rendered body after `create_note` succeeded — never into a file
  that already exists.
- The daily note is `<scope>/journal/YYYY-MM-DD.md`, where the scope is the
  whole store or the pinned repo's folder. `daily.md` seeds a fresh one, else
  the day starts as `# YYYY-MM-DD`. `open_todays_note` tests `is_file()` first,
  so a second press the same day is a plain open and never rewrites the day.
- `paths::migrate_legacy_layout()` runs before logging and marks its scan
  one-shot; name collisions keep both sides and retry on the next start.
- `AppPaths::config_dir()` is the app's settings folder, **not** the store.
- Recovered buffers live at `<config_dir>/recovery/<stamp>-<rand>-<name>`, written
  by `NotesPage::park_recovery` when a buffer conflicts. `src/recovery.rs` owns
  the folder: the listing (`list`), the age label, the containment-checked
  `delete` and the 30-day `purge` run from `NotesPage::new`. A name that does
  not parse is listed with `parked_at: None`, not dropped; delete touches only
  files the folder owns, never a note. Settings → General's row opens the card,
  whose Open is read-only (copy out) — no restore-into-note path.

## Tests

`cargo test -p warp-notes` runs the probes; the capture hooks are
`WARP_NOTES_PAGE=settings|about` and `WARP_NOTES_SHORTCUTS=1`.

- The tree's cursor belongs to `tree_focus`, and the Pinned scope keeps its own
  `pinned_focus` and handler; do not add a window-level tree key handler.
  `list_focus()` is the drawn scope's handle, so a hidden list never takes the
  keys.
- Every dialog and menu hands the keys back through `restore_focus()`, and the
  keyboard sheet returns them to `page_focus`.
- The find bar's hits are cached against the editor's `revision()` and the open
  note, so a reload or a note switch recomputes them before the next Enter.
- `warpui_kit_core::pane_nav` carries the two panes; the editor keeps
  `Tab`/`Shift+Tab` for indent, so `Ctrl+Shift+E` is the way back.
- `Ctrl+K` is the editor's insert-link: the kit binds it in the editor's key
  context, and a binding is dispatched before the page's `on_key_down`. The
  search field's chord is therefore `Ctrl+Shift+K`, handled in the page root
  where nothing owns it; the keycap, the shortcut sheet and that handler must
  name the same chord.
- A tab's caret is saved in `save_for_navigation` and restored after
  `set_value`. The undo stack and the pixel scroll do not travel (the kit
  clears both); do not promise them.
- `UiPrefs.window_box` is sampled on the existing `DISK_POLL` loop and
  written only when it moved — never per frame, and never with a second timer.

The shared build cache and the `.cargo/config.toml` kit override are in
[`local-setup.md`](../warp-suite/docs/agents/local-setup.md).

## App-specific contracts

- Warp Station launches this app with `--store` plus
  `--root`/`--repo`/`--note`; a missing binary makes its notes surfaces show a
  toast and nothing else breaks.
- Text size and palette come from `~/.warp/ui.json` through
  `warpui-kit-core`; this app stores neither and its accent follows the live
  ramp. Do not add a second accent picker. Reduce motion is local to `UiPrefs`.
- The About list fills itself by spawning `<binary> --version` per sibling at a
  two-second deadline, so a sibling that boots a window would flash on every
  start.
- **Tabs are per window and not persisted**; only the active note is
  remembered (`prefs.open_note`), so a `--note` or `--repo` launch never
  restores a stale tab set into another window. Switching tabs parks the
  buffer: the text and the caret travel, the undo stack does not.
- **Delete is immediate plus Undo**, not a confirmation dialog: the note goes
  to Trash and the toast offers Undo for eight seconds; the Trash card is the
  recovery surface.
- **Search is store-wide by default.** The popup's scope chip narrows it to
  the pinned repo; opening a hit outside the tree scope drops the pin so the
  tree and the open note agree.
- **No new external crate for UI shapes.** Reuse the kit's field/menu/
  text-menu controls and the app's own overlay shell; the quick-open card, the
  folder picker and the search results all share it.
- **Rename rewrites wikilinks** (evidence: `rewrite_links_in_scope`); a link
  that already failed to resolve is left alone, and a conflicted buffer is
  skipped rather than clobbered.
- **The list's order is a pure re-sort, not a re-walk.** `src/ui/notes/tree.rs`
  sorts folders before notes always, and notes by name or by `modified`
  descending; both comparators are total (name tie-break) so a sort change
  re-sorts the tree in hand and never touches the disk. The pinned scope keeps
  pin order and is not sorted.
- **Tags come from the parser, and the filter is per window.** `src/tags.rs`
  reads inline `#tag` spans and frontmatter `tags:`; the scan re-uses search's
  caps (2000 files, 2 MiB per note) and runs on the background executor, one
  generation at a time. A filtered note is hidden from the tree only — quick
  open, tabs and search still reach it.
- Still deferred, by decision: drag/drop (this gpui rev has no headless drag
  to prove it with), note history, print, AI actions and orphan-asset cleanup.

## Do not

- Make the app's settings folder the notes store, or point the store at
  `~/.warp/notes`; that folder is the app's data now.
- Add a single-instance guard; multi-instance is the contract.
- Add a second editor or markdown renderer; the live editor is
  `warpui-kit-markdown`.
- Add a permanent delete path outside the Trash dialog.
- Add a per-app build script or installer; the suite's `scripts/` owns those.
