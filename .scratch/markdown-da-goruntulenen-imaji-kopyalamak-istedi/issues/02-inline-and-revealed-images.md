# 02: Inline and source-revealed image targets

**Status:** resolved
**Category:** enhancement
**Blocked by:** 01
**Base:** 9f216bb4c5c14cb5612127556f1ddf8b54f1855e
**Branch:** agent/02-inline-and-source-revealed-image-targets
**Merged:** d124dd3dbc8e38ca00dccd16bbe2c95c25615a84

## What to build

Extend `src/ui/notes/image_menu.rs` hit-testing so every rendered image in the editor opens the image menu, not only an unrevealed block image:

- **Inline images** (`text ![alt](assets/x.png) text`, including inside lists and quotes): use the image object's `range_to_bounds` for the rendered horizontal extent (and the fitted size rules for height), place the rect on the row's bottom edge the kit bottom-aligns images to, and return the object's `src`, source slice and range in `ImageTarget`.
- **Source-revealed block images**: when the editor is focused and the selection touches the image object (so the kit shows the markdown source above the image), offset the image rectangle below the source line using the source caret bounds instead of treating the caret top as the image top. For an inline image whose source is revealed before the image, locate the image to the right of the source rather than at the source start.
- Keep the same `resolve_image_path` rules and skip any object whose image is missing/not loadable (the kit shows its source text, so there is no rendered picture to claim).
- The menu stores the editor revision and image source range; if the document or selection makes the stored target stale while the menu is up, the page closes the menu instead of drawing a menu for moved bytes.

Not in this task: adding `Copy as Markdown`, external Linux clipboard transport, docs.

## Where it lives

- `src/ui/notes/image_menu.rs` — factor the block rectangle computation into a shared object-rectangle helper; add inline and revealed branches; extend `NotesPage::image_target_at` to scan every `InlineObjectKind::Image` in every rendered line, not just whole-line block images. Use `LiveEditorState::range_to_bounds` and `LiveEditorState::selected_range` plus `focus_handle().is_focused(window)` to mirror the kit's reveal rule (`Reveal.touches`).
- `src/ui/notes.rs` — keep the stale check (`note`, `revision`, `range`) in the root overlay condition next to `insert_menu_current`.
- `tests/notes_probe.rs` — add probes using the existing `PNG_BYTES` asset helper.

## Done when

- `cargo test -p warp-notes --test notes_probe right_clicking_an_inline_image_opens_its_menu` passes: a note containing `Before ![dot](assets/shot.png|80x40) after` opens `image-menu` with `image-menu-copy-image` when right-clicked at the inline image's rendered centre (derived from `range_to_bounds` and the `|80x40` size), and `Copy as image` writes the same PNG bytes; right-clicking the surrounding text still opens the kit editor menu and no `image-menu`.
- `cargo test -p warp-notes --test notes_probe right_clicking_a_revealed_image_opens_its_menu` passes: with the caret placed inside the block image's markdown line (source revealed above the image), right-clicking the image below the source opens `image-menu` and copies the image bytes.
- The earlier `right_clicking_a_rendered_block_image_copies_it` probe still passes unchanged.
- `cargo fmt --all --check`, `cargo clippy --locked --all-targets -- -D warnings`, and `cargo test --locked` pass.
