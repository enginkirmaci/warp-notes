# Copy rendered Markdown images as images

**Risk:** medium — the editor's right-click event is intercepted by the app, and image hit-testing duplicates the kit's image fit rules. A wrong rectangle could steal an ordinary editor click or miss a rendered image; the new headless menu/image probes, the existing editor-menu probe, and fmt/clippy/test catch that. Note files are only read; nothing on disk changes.

## Problem

The attached screenshot (`attachments/paste-20261220-143912-55a3.png`) shows a note with a rendered image and its right-click menu. The request is: *"Markdown'da görüntülenen imajı kopyalamak istediğimde imajın Markdown hâlini kopyalıyor. Aslında context menu'de buna bir de 'copy as image' ya da diğer desteklenen formatlarda da kopyalama yapmasını sağlatmamız lazım."* — copying a rendered image should offer copying the image itself (and explicit Markdown), not only the Markdown source.

## Today

The note editor is `warpui_kit_markdown::LiveEditor` (`src/ui/notes/editor.rs:1221`). Its editable context menu is built inside the pinned kit (`kits/warpui-kit-markdown/src/editor/element.rs`, `LiveEditor::render`): Cut / Copy / Paste / Select all, then Bold / Italic / Insert link / Toggle task / Delete line. The kit has `LiveEditor::host_menu` only for read-only surfaces; the editable menu has no host extension point. Its `Copy` copies the selected source (or caret line), so right-clicking a rendered image copies `![alt](src)`.

The app already parses the same document with `warpui_kit_markdown::parse_document` (`InlineObjectKind::Image { src, width, height }`), has the editor's public `range_to_bounds` and the live bounds of `#notes-live`, and writes clipboard images through GPUI (`gpui::ClipboardItem::new_image`, as image paste already reads them in `src/ui/notes/editor.rs:470`). `gpui`'s `ImgResourceLoader` exposes the decoded natural size the kit lays out with.

Changing the kit is a separate repository release (`warp-suite`: edit `kits/`, cut a kit tag, bump the app pin), which this warp-notes run cannot do. The app therefore owns an image-specific menu on its `#notes-live` wrapper: a capture-phase right press on a rendered local image is claimed and opens the app menu anchored at the pointer; every other press falls through to the kit menu untouched.

## Change

1. **Core clipboard module.** New `src/image_clipboard.rs` (exported from `src/lib.rs`): `format_for_path` maps an image extension to `gpui::ImageFormat`, and `write_image(cx, bytes, format)` writes one `ClipboardEntry::Image` through `cx.write_to_clipboard`. Unit tests cover the extension table.
2. **Image menu module.** New `src/ui/notes/image_menu.rs` (declared from `src/ui/notes.rs`) owns:
   - resolving a local Markdown image source exactly as the kit does: reject `http(s)`, percent-decode, absolute path or note-folder / note-folder `assets` candidate that `is_file()`;
   - computing a rendered image's window rectangle from `parse_document`, `LiveEditorState::range_to_bounds`, `Window::use_asset::<gpui::ImgResourceLoader>` natural size, and the kit's requested-size/fit-width rules (`requested_size`/`fit_width`) against the `#notes-live` column (`1.5 em` side margins, `em = theme::font_note()`);
   - `ImageMenu { note, revision, range, markdown, path, x, y }`, `NotesPage::image_target_at`, `open_image_menu`, `copy_menu_image`, `close_image_menu`, and `render_image_menu` (scrim + anchored `popover_card`, rows via `dialogs::menu_item`, debug selectors `image-menu`, `image-menu-copy-image`, `image-menu-copy-markdown`).
3. **Wiring.** `src/ui/notes.rs` adds `mod image_menu;`, `image_menu` and shared `live_bounds` fields beside `insert_menu`/`splitter_drag`, the root overlay layer, an Escape branch, and stale-menu cleanup. `src/ui/notes/editor.rs` `render_editor` records `#notes-live` bounds through a full-size `canvas` and adds `capture_any_mouse_down` on `#notes-live`: on a right press over a rendered image it calls `cx.stop_propagation()`, sets the menu and notifies; otherwise it leaves the event to the kit. Copying reads the file bytes, maps the format, writes the GPUI clipboard image, closes the menu and shows the Info notice `copied image` (or an Error notice on read failure).
4. **Copy as Markdown and lifecycle.** Add the `Copy as Markdown` row (exact source slice of the image object) and close the menu on Escape, outside press, note/tab/section switch, and editor revision/selection change; a non-image right press clears any stale image menu before the kit menu opens. Update `README.md`'s editor feature line and `AGENTS.md`'s app-specific contracts.
5. **Linux external clipboard.** GPUI's Linux backend offers only text MIME types for `write_to_clipboard`, so on Hyprland a copied image never reaches another app. Extend `src/image_clipboard.rs` to additionally pipe the same bytes to `wl-copy --type <mime>` when `WAYLAND_DISPLAY` is set (else `xclip -selection clipboard -t <mime>` when `DISPLAY` is set), detached and non-fatal, only outside tests (`cx.is_test()`); the GPUI clipboard write stays first so probes and in-app paste keep working.

Two designs were plausible for the menu: extend the kit's editable `host_menu` (clean, but needs a new kit tag and pin bump outside this run) or own the image-target context menu in the app. The app-owned route keeps this run shippable against `kits-v0.2.224`; the kit menu remains the owner for every non-image press.

## Acceptance criteria

- Right-clicking an unrevealed block image (alone on a line) or an inline image in the open note shows `image-menu` anchored at the pointer with `image-menu-copy-image` and `image-menu-copy-markdown`; the kit's editor menu does not open for that press (`kbd:ctrl-c` absent), and `image-menu-copy-image` is not offered for an image with no readable local file.
- Activating `Copy as image` puts a `ClipboardItem` with one `ClipboardEntry::Image` on the clipboard whose `bytes` equal the source file's bytes and whose `format` matches its extension (PNG in the probes); the menu closes and the Info notice reads `copied image`.
- Activating `Copy as Markdown` writes the image's exact Markdown source as a string clipboard item and closes the menu; a failed read shows an Error notice and changes no clipboard.
- Escape, an outside left/right press, a note/tab/section switch, or an editor edit/caret move closes the menu; the next non-image right press still opens the kit's editor menu.
- Existing note probes pass unchanged, including image paste and the editor context menu; `cargo fmt --all --check`, `cargo clippy --locked --all-targets -- -D warnings`, and `cargo test --locked` pass.
- On Linux outside tests, `write_image` selects `wl-copy --type <mime>` for a Wayland session and `xclip -selection clipboard -t <mime>` for X11 and pipes the image bytes to its stdin; unit tests pin the command selection and GPUI clipboard write.

## Tasks

| # | Task | Size | Blocked by | Done when |
| --- | --- | --- | --- | --- |
| 01 | Image context menu with Copy as image for block images | L | — | `right_clicking_a_rendered_block_image_copies_it` proves the menu, clipboard image bytes, and unchanged text right-click menu |
| 02 | Inline and source-revealed image targets | M | 01 | `right_clicking_an_inline_image_opens_its_menu` passes for an inline image and a revealed block image |
| 03 | Copy as Markdown, menu lifecycle, and docs | M | 02 | `image_menu_copies_markdown_and_closes_on_navigation_and_escape` passes; README/AGENTS updated |
| 04 | Linux system clipboard bridge for copied images | M | 01 | `cargo test -p warp-notes image_clipboard` passes for Wayland/X11 command selection and format mapping |

## Out of scope

- Changing `warpui-kit-markdown`, a kit tag, or the app's kit pin.
- Fetching remote `http(s)` images or `data:` URIs for copying; right-clicking those keeps the editor's existing menu (their local path is unavailable).
- Transcoding images between formats; copied bytes and format are the source file's own.
- Saving an image to disk, opening it in another app, dragging it, or editing its Markdown through the image menu.
- The note row menu / command palette export rows (`Copy as Markdown` / `Copy as HTML` for the whole note) stay as they are.

## Open questions

None.
