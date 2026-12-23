---
verdict: ready
---

# Review — Task 01: Image context menu with Copy as image for block images

Reviewed `git diff main...HEAD` (commit `632c0b2`) against
`issues/01-image-context-menu-copy-as-image.md` and `spec.md`.

## What I checked

- **Spec / Done when**
  - `src/image_clipboard.rs` (declared from `src/lib.rs`): `format_for_path` covers
    png, jpg/jpeg, gif, webp, bmp, tif/tiff, ico, svg and pnm case-insensitively;
    `write_image` writes one `ClipboardItem::new_image(&Image::from_bytes(...))`.
    Extension-table unit tests cover positives, case variants, and unknown/missing.
  - `src/ui/notes/image_menu.rs`: `resolve_image_path` mirrors the kit
    (`kits/warpui-kit-markdown/src/editor/images.rs`): rejects `http(s)`, uses the
    same percent-decoder, accepts absolute paths, else tries `note_dir` then
    `note_dir/assets`, requiring `is_file()`. `requested_size`/`fit_width` are
    line-for-line equivalent to the kit and fit against the `#notes-live` width
    with the editor's own `unbounded_column` + `margin_x_em(1.5)` geometry and
    `theme::font_note()` em. Block-image detection mirrors the kit's
    `block_image` (trimmed whole line of a `Paragraph`, `InlineObjectKind::Image`).
    The image top uses `range_to_bounds(line start)`, which equals the kit's
    `LaidImage.y` (top pad 0, empty text box height 0) for an unrevealed block
    image; x uses the kit's `column_x`.
  - `ImageMenu` has the required fields; `open_image_menu` clears the other
    popover menus; `image_menu_current` drops the menu when the section changes
    or the stored note is no longer open (or the revision/source slice moved);
    `copy_menu_image` reads the file, maps format, writes the GPUI clipboard
    image, closes the menu, and posts `copied image` Info / error notice with no
    clipboard write on failure; `render_image_menu` is the same scrim + anchored
    `popover_card` shell as `render_insert_menu`, with `image-menu` and
    `image-menu-copy-image` selectors and the `Copy as image` row.
  - `src/ui/notes.rs`: `mod image_menu;`, `image_menu`/`live_bounds` fields,
    Escape branch, and overlay render wired consistently with `insert_menu`.
  - `src/ui/notes/editor.rs`: bounds-recording `canvas` inside `#notes-live`,
    `relative()` on the wrapper, and `capture_any_mouse_down` handling only
    `MouseButton::Right`; hits stop propagation and open the menu, misses return
    untouched so the kit's text menu still opens.
  - `tests/notes_probe.rs`: `right_clicking_a_rendered_block_image_copies_it`
    asserts menu/row presence, absence of `kbd:ctrl-c`, exact `ClipboardEntry::Image`
    bytes and `ImageFormat::Png`, menu close, `copied image` notice, and that a
    plain-text right-click still opens the kit menu.
- **Deviation checked**: the task text names `window.use_asset`, but the
  implementation uses `window.get_asset`. In this pinned `gpui 0.3.0`,
  `use_asset` calls `Window::current_view()`, which asserts paint/prepaint only
  (`window.rs:6340`), so calling it from a mouse handler is wrong; `get_asset`
  (`cx.fetch_asset`) reads the cache the kit's layout already populated. The
  probe confirms the natural size resolves.
- **Verification run**
  - `cargo test --locked -p warp-notes --test notes_probe right_clicking_a_rendered_block_image_copies_it` — 1 passed.
  - `cargo test --locked -p warp-notes --lib image_clipboard` — 2 passed.
  - `cargo test --locked -p warp-notes --lib image_menu` — 2 passed.
  - `cargo fmt --all --check` — clean.
  - `cargo clippy --locked --all-targets -- -D warnings` — clean.
  - `cargo test --locked` — full suite passes (215 notes probes plus the other probes/lib tests).

## What I fixed

Nothing. No small defects found to commit on the branch.

## What remains

Nothing blocking this task. Inline/revealed images (`Copy as Markdown` row,
lifecycle on caret/selection, Linux clipboard bridge, README/AGENTS docs) are
explicitly out of scope for task 01 and belong to tasks 02–04.
