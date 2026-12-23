# 01: Image context menu with Copy as image for block images

**Status:** resolved
**Category:** enhancement
**Blocked by:** None
**Base:** d7087341879176601a7bdb1482e4cb74c24d641c
**Branch:** agent/01-image-context-menu-with-copy-as-image-for-blo
**Merged:** 0a552f9937fdb91e924132a0255fe89412327ee5

## What to build

Right-clicking a rendered local block image in the open note's editor opens an app-owned image context menu instead of the editor's text menu, and the menu's `Copy as image` row puts the image file's own bytes and format on the GPUI clipboard.

- Add `src/image_clipboard.rs` (declared in `src/lib.rs`):
  - `pub fn format_for_path(path: &Path) -> Option<gpui::ImageFormat>` covering png, jpg/jpeg, gif, webp, bmp, tif/tiff, ico, svg and pnm (case-insensitive).
  - `pub fn write_image(cx: &mut gpui::App, bytes: Vec<u8>, format: gpui::ImageFormat)` calling `cx.write_to_clipboard(ClipboardItem::new_image(&gpui::Image::from_bytes(format, bytes)))`.
  - Unit tests for the extension table.
- Add `src/ui/notes/image_menu.rs` (declared from `src/ui/notes.rs`):
  - `resolve_image_path(note_path: &Path, src: &str) -> Option<PathBuf>`: reject `http://`/`https://`; percent-decode the same escapes the kit decodes; accept an absolute path, else try `note_dir.join(src)` then `note_dir/assets.join(src)` and return the first that is a file.
  - Block-image hit-testing: parse `editor.value()` with `warpui_kit_markdown::parse_document`, find an `InlineObjectKind::Image` whose range equals the trimmed line of a `LiveLineKind::Paragraph`, load its natural size through `window.use_asset::<gpui::ImgResourceLoader>(&Resource::Path(path.into()), cx)`, and compute the rendered rectangle from the object's `|width`/`|WxH` suffix, the kit's requested-size and fit-to-column-width rules, and `LiveEditorState::range_to_bounds` for the top; use the `#notes-live` bounds captured from a full-size `canvas` and the editor column geometry (`margin_x_em = 1.5`, `em = theme::font_note()`).
  - `ImageMenu { note, revision, range, markdown, path, x, y }`, `NotesPage::image_target_at`, `open_image_menu`, `copy_menu_image`, `close_image_menu`, and `render_image_menu`: a full-window scrim plus anchored `popover_card` (the same shell as `render_insert_menu`), rows built with `super::dialogs::menu_item`, with debug selectors `image-menu` and `image-menu-copy-image`; the row label is `Copy as image`.
  - Copying reads the file at the stored path, maps its format with `format_for_path`, calls `image_clipboard::write_image`, closes the menu, and posts `NoticeKind::Info` with `copied image`; a read/format failure posts `NoticeKind::Error` and leaves the clipboard unchanged.
- Wire into `src/ui/notes.rs`: add `mod image_menu;`, an `image_menu` field, a shared `live_bounds` cell beside `search_field_box`/`splitter_drag`, the root overlay layer, and an Escape branch that closes the menu and returns focus to the editor. Keep the menu only while its stored note is still open.
- Wire into `src/ui/notes/editor.rs` `render_editor`: include the bounds-recording `canvas` inside `#notes-live` and add `.capture_any_mouse_down` on `#notes-live` for `MouseButton::Right`. On a hit, call `cx.stop_propagation()`, clear other open menus, set `image_menu` and notify. On a miss, do nothing so the kit's own context menu opens exactly as before.

Not in this task: inline/revealed image hit-testing, `Copy as Markdown`, external Linux clipboard transport, docs. Those are later tasks; keep `image_menu` rendering extensible for the row.

## Where it lives

- `src/lib.rs` — add `pub mod image_clipboard;` beside `pub mod folder;`.
- `src/image_clipboard.rs` — new module with `format_for_path`, `write_image`, unit tests.
- `src/ui/notes/image_menu.rs` — new module; hit test, model, copy action, `NotesPage::render_image_menu`, `NotesPage::image_target_at`, menu lifecycle methods.
- `src/ui/notes.rs` — `mod image_menu;`, imports from `image_menu`, fields `image_menu` and `live_bounds` initialised in `NotesPage::new`, Escape branch near the `insert_menu` branch, overlay draw near `render_row_menu`/`render_insert_menu`.
- `src/ui/notes/editor.rs` — `NotesPage::render_editor` around `#notes-live` (line 1308) and `NotesPage::editor_element` (line 1221); use `gpui::canvas` like `render_splitter` in `src/ui/notes/titlebar/body.rs`.
- `tests/notes_probe.rs` — add the probe below; `PNG_BYTES` (line 824), `hold_home`, `open_page`, `temp_home`, `bounds`, `VisualTestContext`, `range_to_bounds`, `editor_handle`, `editor_value`, and `cx.read_from_clipboard()` are already available.

## Done when

- `cargo test -p warp-notes --test notes_probe right_clicking_a_rendered_block_image_copies_it` passes. The probe seeds a note containing `![shot](assets/shot.png|160x120)` with `PNG_BYTES` written to `assets/shot.png`, opens it, draws the frame, right-clicks the image centre computed from the `#notes-live` bounds and the image's line position, and asserts:
  - `image-menu` and `image-menu-copy-image` exist and the editor's `kbd:ctrl-c` menu keycap is absent;
  - clicking `image-menu-copy-image` puts exactly one `ClipboardEntry::Image` on the clipboard whose `bytes` equal `PNG_BYTES` and whose `format` is `ImageFormat::Png`, closes the menu, and shows `copied image`;
  - right-clicking a plain text line of the same note opens no `image-menu` and still shows the kit editor menu (`kbd:ctrl-c` present).
- `cargo test -p warp-notes image_clipboard` passes the extension mapping unit tests.
- `cargo fmt --all --check`, `cargo clippy --locked --all-targets -- -D warnings`, and `cargo test --locked` pass.
