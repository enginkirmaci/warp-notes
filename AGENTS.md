# warp-notes — agent instructions

Read [`../warp-suite/AGENTS.md`](../warp-suite/AGENTS.md) first. This file adds
only the app-specific facts. The user-facing description is in
[`README.md`](README.md).

## Shape

One crate, `warp-notes`. `src/lib.rs` is the probe boundary (the probes build
the real `NotesPage`); the binary is a thin bootstrap.

The app builds on Linux and Windows: Windows uses native folder opening
(`explorer`) and the release binary uses the Windows GUI subsystem; its release
publishes a Linux tarball and a Windows portable ZIP. `.github/workflows/ci.yml`
calls the shared gate without `windows: true`, so the CI gate runs on Linux
only and the Windows build is not verified there.

## Launch contract

```text
warp-notes [--store <path>] [--repo <name>] [--root] [--note <path>] [-V|--version]
```

- `--store` — the store root, default `~/notes`.
- `--repo` — pin the tree to one repository's folder; the titlebar's up button
  climbs back to the whole store.
- `--root` — open the whole store outright, beating both `--repo` and the
  remembered scope (Warp Station's titlebar sends it).
- `--note` — open that note right away. It must stay inside the store, and a
  relative path may not traverse with `..`.
- `--version`, `-V` — print the support version line and exit before logging
  or opening the window.
- Unknown args are ignored so a stale shortcut never blocks the window.
- **Multi-instance is free**: every launch opens its own window, and the window
  outlives Warp Station.

## Store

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

`.flow/workflow.toml` is this repository's Warp Flow template; its gates are
the CI checks and its `bump` gate runs `scripts/bump.py`. The writer's
`manifests()` skips `.worktrees/` and `.scratch/` so a run's own task
checkouts are never bumped as part of this checkout.

- The tree's cursor belongs to `tree_focus`, and the Pinned scope keeps its own
  `pinned_focus` and handler; do not add a window-level tree key handler.
  `list_focus()` is the drawn scope's handle, so a hidden list never takes the
  keys. `tree_cursor` is only set for a note the drawn list actually shows
  (a tag filter can hide a note opened from quick open), and tree verbs read
  `cursor_in_scope`, never the bare cursor. The chip row is its own keyboard
  pane: a key it leaves unhandled must not fall through into tree verbs.
  `Shift+F10` in either list anchors the row menu to the cursor row's
  bottom-left (from the drawn viewport and scroll offset); pointer-opened
  menus keep the pointer position.
- Every dialog and menu hands the keys back through `restore_focus()`, and the
  keyboard sheet returns them to `page_focus`.
- The find bar's hits are cached against the editor's `revision()` and the open
  note, so a reload or a note switch recomputes them before the next Enter.
  A document edit refreshes the hits and count without moving the editor
  selection; only an explicit query change selects the first match.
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
- **The disk poll stands down while the window is hidden.** `poll_wanted` is
  the whole rule: `None` (no report yet) polls like a visible window, and only
  `Some(false)` skips. The catch-up is the visibility observer reconciling once
  on the frame the window comes back, so nothing a reader would see is skipped.
  Do not turn this into a longer interval — the poll is 67 µs on a 51-note
  store and 850 µs on 2000 notes, and `same_tree` already installs nothing when
  the store did not move.
- **The list head is its own keyboard pane.** `tag_focus` owns the chip row:
  `Alt+T` focuses it, `list_nav`'s keys walk the chips, `Enter`/`Space` picks,
  `Escape` hands the keys back to `list_focus()`. The cursor
  (`tag_cursor`) and the filter (`tag_filter`) are separate state — moving the
  cursor must not narrow the list. `Alt+S` toggles `UiPrefs.sort`.

The shared build cache and the `.cargo/config.toml` kit override are in
[`local-setup.md`](../warp-suite/docs/agents/local-setup.md).

## App-specific contracts

- Warp Station launches this app with `--store` plus
  `--root`/`--repo`/`--note`; a missing binary makes its notes surfaces show a
  toast and nothing else breaks.
- Text size and palette come from `~/.warp/ui.json` through
  `warpui-kit-core`; this app stores neither and its accent follows the live
  ramp. Do not add a second accent picker. Reduce motion is stored in `UiPrefs`;
  the effective state also honors the system's reduced-motion preference.
- The About list fills itself by spawning `<binary> --version` per sibling at a
  two-second deadline, so a sibling that boots a window would flash on every
  start.
- **Open tabs persist and come back on relaunch**: the ordered store-relative
  strip lives in `prefs.open_tabs` (capped at 50, normalized on load) and
  `prefs.open_note` still names the active tab. Bare and `--root` launches
  restore the surviving non-preview tabs and their active note; `--note` and
  `--repo` launches never adopt that saved strip. Multi-instance writes stay
  last-writer-wins in the shared settings file, `closed_tabs` (`Ctrl+Shift+T`)
  stays per window and unpersisted, and `apply_store_path` clears `open_tabs`
  with `open_note`. Switching tabs parks the buffer: the text and the caret
  travel, the undo stack does not.
- **Delete is immediate plus Undo**, not a confirmation dialog: the note goes
  to Trash and the toast offers Undo for eight seconds; the Trash card is the
  recovery surface.
- **Every buffer a Trash takes with the entry is parked first.**
  `trash_path` writes the open buffer, then calls `park_scope` before
  `trash_entry`; `park_scope` writes a recovery copy for every `dirty` path
  equal to or under the entry and returns the list, and `drop_parked` drops
  them only after the move succeeded. `park_recovery` returns its result: a
  failed copy cancels the Trash before the note moves, and a failed Trash
  leaves the editor and its parked buffers as they were. `dirty` also holds
  notes that are *not* open (a parked conflict never writes a recovery file of
  its own), and the Trash moves their only disk copy, so a `retain` without
  the park destroys the text.
- **Search is store-wide by default.** The popup's scope chip narrows it to
  the pinned repo; opening a hit outside the tree scope drops the pin so the
  tree and the open note agree. That includes the new-tab paths (search
  Ctrl+Enter and quick open), and dropping the pin resets the chip to all
  notes and reruns an active query. A new term clears the previous hits until
  its walk lands; a programmatic clear bumps the generation so an in-flight
  walk cannot repopulate the field.
- **Quick open creates only on an explicit row.** A non-empty query with no
  existing note file name (case-insensitive, anywhere in the loaded store)
  appends one `Create "<name>" in <folder>` slot after every match. The name is
  sanitized; the folder is `create_folder_target()` — the tree cursor's folder,
  else the open note's, else the scope root. The row writes through
  `notes_core::create_note`, then opens the note; an exact existing name
  suppresses it. `palette_slots` is the single ordered source for drawing,
  selection and Enter; `palette_rows` and the probe still return notes only.
  Selection indexes slots, not that note-only list, so the last Create row has
  to be accounted for when mapping a probe index back. Arrows/End include the
  Create row, and `Ctrl+Enter` opens the new note in a new tab. A failed create
  leaves the card up with its toast. The form stays for folder/template choices.
- **Ctrl+Shift+P is the command palette, not another quick open.**
  `src/ui/notes/commands.rs` owns the curated `COMMANDS` table, the
  `CommandPaletteMode::{Commands, Templates}` state, `command_rows` and the
  modal card. Every arm calls the same method its menu, button or chord calls;
  `command_available` hides the open-note verbs (`Outline and links`,
  `Duplicate note`, `Copy as Markdown`, `Copy as HTML`) until a note is open.
  Commands that need the Notes surface call `ensure_notes_section()`, and
  `New note…` or a chosen template calls `reveal_list()` before the create
  form — `focus_list` shares that helper. "New from template…" swaps the same
  card into `Templates`; the template list is read once into
  `command_templates` when entering the mode, and picking one opens the form
  through `open_create_form_from_template`. The page root checks the shifted
  chord before the plain `Ctrl+P` branch, and the shortcut sheet names it.
  Escape or another close restores the editor when a note is open in Notes,
  else the page/list focus. `overlay_owns_screen` and `close_top_overlay`
  include the card. No recent-command list or visible mouse entry yet; the
  first set stays curated.
- **The one-key AI rewrite is the only AI action, by decision.**
  `src/ui/notes/ai.rs` owns it. It is selection-only (non-empty,
  non-whitespace, ≤ 8 KiB), offered from the command palette and the open
  note's row menu (no shortcut), and calls the shared
  `warpui_kit_platform::ai_action` runner: protocol-4 `run-prompt`, workspace
  `general`, `background: true`, no tools, no GUI. The kit appends the
  no-tools suffix; the app sends only the selection (no note path, title,
  store or whole note) and the selection/answer are never logged or toasted.
  Capture the note path, editor revision, selection range and original text;
  apply with `set_selected_range` + `insert` only while all of them are
  unchanged and the note is not conflicted, else show the read-only fallback.
  Undo is per-open-buffer (Ctrl+Z restores after autosave and the restored
  text persists; the undo stack does not survive reload/tab switch/close).
  The selection leaves the app to the configured Agent harness and persists
  in Agent's durable run record; disclose that in the README when the policy
  changes. Each terminal outcome writes one contentless tracing line (action
  id, outcome, duration) to the existing log, and an immediate undo of an
  applied rewrite adds one contentless `undone` line; no prompt, answer or
  context.
  The command is disabled with a reason when there is no selection,
  the selection is too large, Agent is unavailable, or a rewrite is in flight.
  `tests/notes_probe.rs`'s `ai_rewrite_probe` module exercises it against a
  fake protocol-4 door in a scratch HOME (no real `~/.warp`).
- **`[[` in the live editor completes note targets from the window's scope.**
  `src/ui/notes/link_completion.rs` owns the picker, the pure `link_context_at`
  shape, the code/comment guard and the create target. It is app-only: the
  keys are bound in the kit's existing `LiveEditor` context (the page owns the
  actions and propagates them when the picker is down), and `range_to_bounds`
  anchors the card at the caret, so the kit pin stays untouched. The editor
  keeps focus; the card has no scrim and takes no focus. A plain `[[target`
  before its closers opens it; code fences, inline code, comments, and links
  with a `|`, `#` or `^` suffix (alias, heading, block ref) do not. Candidates
  are the note names the editor already resolves against, cached with
  `note_names_stale`; the current note is skipped and at most six matches
  show. A target with no exact file name appends `Create "<name>"` and
  `Create and open "<name>"` (sanitized, so the link text does not carry
  separators); both write beside the open note, the first leaves that note
  current, the second saves its new link and opens the created note. Escape
  suppresses that link; a later edit outside it clears the suppression.
  Enter/Tab replace the whole auto-paired link in one editor edit. When the
  editor's frame is a keystroke behind, the picker asks for one more frame
  rather than drawing at a stale caret. No alias, heading or embed completion
  yet.
- **The image menu is the app's own context menu on rendered local images.**
  `src/ui/notes/image_menu.rs` resolves a Markdown image source to a readable
  local file (`http(s)` and missing files are skipped) and intercepts a right
  press over a rendered image on `#notes-live` before the kit; every other
  right press keeps the kit editor menu. It opens `image-menu` anchored at the
  pointer with `image-menu-copy-image` (only when a local file resolved) and
  `image-menu-copy-markdown`; the latter writes the image object's exact source
  slice and never reads the file. The editor keeps the keyboard on open;
  Escape, a left/right press outside the card, a note/tab/section switch, an
  editor revision or selection change, or a modal card/command palette drops
  the menu, and a non-image right press clears any stale menu before the kit
  menu opens.
- **An image file in the tree is an asset row, never a note.**
  `notes_store::is_asset_path` (the formats the image clipboard can copy) is the
  one rule. Assets sort after notes by name, never count as notes, hide under a
  tag filter, and take no rename, duplicate or trash key. A click opens
  `src/ui/notes/asset_preview.rs`, which decodes the file before the card draws
  and moves no note, tab or history.
- **A modal card owns the keyboard; a popover menu does not.** While a card is
  open the root handler returns before any global chord, and Escape closes
  only the top card. Toasts paint above a card's scrim but stay below a
  popover menu.
- **The format bar is a shell over the editor's own commands.** Every `fmt-*`
  button maps to `warpui_kit_markdown::Format` and calls
  `LiveEditorState::apply_format`; do not reintroduce the old
  `apply::markdown_apply` path, which disagrees on empty lines. Each button and
  each Ekle menu row puts the keyboard back in the editor so typing continues.
  Active block state (`format_state()`) is cached on the open note, the editor
  revision and the selected range — a caret move does not bump the revision.
  The `fmt-insert` Ekle menu is a non-focus popover over a scrim: the editor
  keeps the keyboard, and the menu closes on Escape, an outside click, a note
  switch, or a change to the editor revision/selection.
- **Slash commands are a line-start keyboard door.**
  `src/ui/notes/slash_menu.rs` owns the menu: a `/` at column 0 of a normal
  line opens the catalog, the parser guard keeps code, frontmatter and table
  lines ordinary text, and the token stays in the note until accepted. Accept
  removes it and runs the kit op in one undo step (`apply_format_removing` for
  formats, `insert_*_removing` for Table/Callout/Footnote) so Undo restores the
  token with the caret after it; every row returns focus to the editor. The
  token's typed end is remembered from the last text change: moving the caret
  inside the token re-filters, resets the selection and still accepts the whole
  typed token. The menu is a non-focus popover with no scrim; its
  Up/Down/Enter/Tab/Escape bindings are registered after link completion's and
  propagate when no menu has rows, and the two pickers never coexist. Escape
  suppresses that token until it is removed; the menu closes on blur, note
  switch/reload, overlay or leaving the token. Highlight and Footnote are also
  Ekle-menu rows; Footnote numbering (table-cell refs included), the appended
  definition, the code/frontmatter insert guard and footnote click navigation
  (reference ↔ definition label) live in the kit, not here.
- **No new external crate for UI shapes.** Reuse the kit's field/menu/
  text-menu controls and the app's own overlay shell; the quick-open card, the
  command palette, the folder picker and the search results all share it.
- **Rename rewrites wikilinks** (evidence: `rewrite_links_in_scope`); a link
  that already failed to resolve is left alone, and a conflicted buffer is
  skipped rather than clobbered. The open buffer is one editor edit on the
  frame that confirms (so `Ctrl+Z` restores the old targets); the disk pass
  walks the scope on the background executor behind a generation, and each
  note goes through `write_checked`, so a file that changed during the walk is
  a conflict. The toast lands with the pass, not before it.
- **The drawn tree's membership is a set, not a walk.** `note_membership` and
  the path→item map `note_items`, plus the absolute `pinned_set`, are built by
  `adopt_tree_sorted`/`rebuild_filtered_tree` (or pin/store changes) and read
  by the head's counts, the pinned rows, and a row's star; all run per frame,
  and under a chip a walk of the tree is `O(pins x notes)`. `tests/notes_probe.rs`'s
  counts probe asserts the per-frame path moved neither build counter nor the
  thread-local note-path walk counter — do not reintroduce a `collect_note_paths`
  call in a frame. Only the opening tree load is synchronous; a later scope
  change (Up, an outside search hit, store switch) walks on the background
  executor behind `refresh_generation` and `tree_walk_pending`.
- **The list's order is a pure re-sort, not a re-walk.**
  `notes_store::sort_tree` is the order: folders before notes always, then
  notes by name or by `modified` descending; both comparators are total
  (case-insensitive name tie-break) so a sort change re-sorts the tree in
  hand and never touches the disk. The pinned scope keeps pin order and is
  not sorted.
- **The page is one file per surface.** `src/ui/notes.rs` is the module root
  (struct, `new`, `Render`); `src/ui/notes/{tree,editor,palette,commands,ai,asset_preview,image_menu,link_completion,slash_menu,tabs,dialogs,`
  `trash,recovery,templates,store,util,probe,notices}.rs` own their surfaces,
  and `src/ui/notes/titlebar/` is a directory module of its own
  (`bar,search,rail,tabs,body,toasts,types,util`). Child modules see the
  ancestor's private fields, so a new field needs no visibility widening; an
  item that a *sibling* of a nested module names must be `pub(in
  crate::ui::notes)` and re-exported from that module's root — a child cannot
  re-export past its own parent. Put new work in the surface file, not back in
  the root.
- **Tags come from the parser, and the filter is per window.** `src/tags.rs`
  reads inline `#tag` spans and frontmatter `tags:`; the scan re-uses search's
  caps (2000 files, 2 MiB per note) and runs on the background executor, one
  generation at a time. The chips set `tag_filter` (never persisted); both the
  filter and the order are views, so `self.tree` stays the store's own tree and
  quick open, tabs and search still reach a note the chips hide.
- **A drop goes through `move_entry`.** The drag payload is the entry's path
  (never a row snapshot), so a drop moves what is on disk now. `accepts_drop`
  refuses the entry itself, its own descendant, and **its current parent** —
  the last one because `move_entry` answers `Ok(new_path == target)` for a
  same-folder drop, so without the guard a no-op raises a "note moved" toast.
  A drop into a collapsed folder expands it, or the row reads as a delete.
  gpui's `on_drag`/`on_drop` path *is* headless-provable: press, one move past
  the 2 px threshold, one move onto the target, release.
- **The export walks the parser, and the escape is the boundary.**
  `src/export.rs` renders `parse_document`'s own lines and spans into one
  self-contained HTML page; every text node goes through `escape`, so a note
  carrying `<script>` reads as text. There is no second markdown scanner and no
  file-writing export.
- **An export never acts on the reader.** Escaping is right for text and wrong
  for an attribute that *runs*: `safe_href` allows only `http:`/`https:`/
  `mailto:` and relative paths or `#anchor`, so `[x](javascript:…)` exports as
  its label in a `.link-off` span instead of a live anchor, and an image is
  never fetched — a remote or local `src` is omitted and its alt text stands
  in; only a `data:image/…` URI, which *is* the image, keeps an `<img>`.
- **Only errors mirror to the desktop, only while the window is away.**
  `src/notify.rs` is the pure gate over the suite's
  `warpui_kit_platform::desktop_notify`; the focus bit comes from the existing
  window-activation observer (no second observer, no timer), and `publish` is
  skipped under `cx.is_test()` so no probe pops a real bubble. Settings →
  General's switch is the only knob.
- Still deferred, by decision: note history, print and orphan-asset cleanup.

## Do not

- Make the app's settings folder the notes store, or point the store at
  `~/.warp/notes`; that folder is the app's data now.
- Add a single-instance guard; multi-instance is the contract.
- Add a second editor or markdown renderer; the live editor is
  `warpui-kit-markdown`.
- Add a permanent delete path outside the Trash dialog.
- Add a per-app build script or installer; the warp-installer engine and its shared
  installer template own those.
