# 03: Copy as Markdown, menu lifecycle, and docs

**Status:** resolved
**Category:** enhancement
**Blocked by:** 02
**Base:** c76460f5b7aa9c119193f964db4451d8bbdf6957
**Branch:** agent/03-copy-as-markdown-menu-lifecycle-and-docs
**Merged:** 89e2b6138f337c81ec86af3695a9e4d50ce3881e

## What to build

Complete the image menu's second format and its dismissal/lifecycle rules, and record the app contract:

- Add the `image-menu-copy-markdown` row (label `Copy as Markdown`) to `render_image_menu`: it writes the image object's exact source slice (for example `![shot](assets/shot.png|160x120)` or `![[embed]]`) as a `ClipboardItem::new_string`, closes the menu, and posts the Info notice `copied as Markdown`. No file read is required, so the row is present whenever the menu opens; it never changes the GPUI image clipboard.
- Dismissal and lifecycle:
  - Escape closes the image menu and returns focus to the editor (matching `close_insert_menu`), without assigning selection changes beyond what the editor already had.
  - The scrim closes on left and right mouse-down outside the card.
  - Switching note/tab or section (`Section::Settings`/`About`), or any editor revision/selection change that makes the stored target stale, drops the menu without acting; opening a modal card/command palette closes it.
  - A right press on non-image editor content clears a stale `image_menu` before the capture handler returns, so the kit's own context menu opens with no image menu left behind.
- Remote-source images (`http(s)`) and images whose local file cannot be resolved must not show `Copy as image`: the capture handler must not claim them for the image menu (they keep the kit editor menu, or if an image menu was already open it closes and kit handles the press), so a user never sees a copy-image row that cannot read bytes.
- Update `README.md`'s editor feature bullet to mention right-clicking a rendered image for `Copy as image` / `Copy as Markdown`, and add an app-specific contract paragraph to `AGENTS.md` recording: the app owns the image-target context menu on `#notes-live`, the kit editor menu remains for non-image clicks, local images only, and the menu's selectors.

Not in this task: Linux external clipboard transport (task 04), further hit-test geometry changes.

## Where it lives

- `src/ui/notes/image_menu.rs` — add the Markdown row and method; adjust `open_image_menu`/`close_image_menu` so they don't steal focus on open and restore the editor focus on Escape; make `ImageMenu` carry the source slice needed for the Markdown row and the availability of a local readable path for the Copy as image row.
- `src/ui/notes.rs` — Escape branch next to the `insert_menu` branch, stale-menu cleanup in `Render` near the insert-menu check, and `overlay_owns_screen`/modal cleanup if a modal is up while the image menu exists; clear `image_menu` in `render_editor` capture handler on a miss.
- `README.md` — editor feature list line(s) around the editor description.
- `AGENTS.md` — `## App-specific contracts` bullet near the markdown/editor contracts.
- `tests/notes_probe.rs` — add the lifecycle probe; reuse `right_click`, `click`, `bounds`, `open_page`, `temp_home`, `editor_handle`, and clipboard read helpers.

## Done when

- `cargo test -p warp-notes --test notes_probe image_menu_copies_markdown_and_closes_on_navigation_and_escape` passes. It asserts:
  - opening the image menu on a block image and clicking `image-menu-copy-markdown` writes a string clipboard item equal to the image's exact Markdown source and closes the menu;
  - reopening it and pressing Escape closes `image-menu` and puts keyboard focus back in the editor;
  - reopening it and clicking the scrim outside the card closes it;
  - reopening it and switching to another note (or section) removes `image-menu` without copying anything;
  - right-clicking a remote image (`![r](https://example.com/a.png)`) or an image whose file is absent opens no `image-menu` and leaves the kit editor menu available.
- The block/inline/revealed copy-image probes from tasks 01 and 02 still pass.
- `README.md` and `AGENTS.md` contain the new contract text.
- `cargo fmt --all --check`, `cargo clippy --locked --all-targets -- -D warnings`, and `cargo test --locked` pass.
