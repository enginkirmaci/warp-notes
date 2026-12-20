# 01: Fill the detail pane with the note body and text column

**Status:** ready-for-agent
**Category:** enhancement
**Blocked by:** None
**Branch:** agent/01-fill-the-detail-pane-with-the-note-body-and-t

## What to build

The note detail pane's body and its live text column stop being a centred, capped
reading column and fill the width between the head's left and right insets:

- `#notes-editor-body` fills `#notes-editor-column` edge to edge — no
  `shell::READING_WIDTH` cap and no horizontal auto-margins. Its find bar,
  conflict bar, live editor and status strip now span the full detail width.
- The `LiveEditor` no longer stops the text column at the kit's 43.75 em (700 px)
  readable measure. It uses the full host width with a symmetric 1.5 em side
  margin, which at the note text size equals the head's `shell::DETAIL_PADDING`
  (24 px at default text size) on both sides. Images, tables, bands and the
  caret all follow the same wider column.
- The status strip gets the same `DETAIL_PADDING` horizontal padding so its left
  count and right `Ln, Col` keep a 24 px gutter instead of touching the pane
  edges.
- Add the headless probe `the_note_body_and_text_spread_across_the_detail_pane`
  in `tests/notes_probe.rs`. Use a note that is one long paragraph (e.g.
  `"aa bb ".repeat(220)`) so its first visual row wraps before the old cap but
  spans most of the pane after the change.

Not in this task: read-only surfaces (recovery preview, About licence, cards),
settings layout, vertical spacing, and kit changes — both builder methods
already exist on the pinned tag `kits-v0.2.203`.

## Where it lives

- `src/ui/notes/titlebar/body.rs`, `NotesPage::render_body` — the
  `notes-editor-body` div at lines 34-53: drop
  `.max_w(px(theme::scaled(shell::READING_WIDTH)))` and `.mx_auto()`; correct
  the comment on line 29.
- `src/ui/notes/editor.rs`, `NotesPage::editor_element` (lines 938-945): add
  `.unbounded_column()` and `.margin_x_em(1.5)` to the `LiveEditor` builder.
  The kit API is `LiveEditor::unbounded_column` / `LiveEditor::margin_x_em` in
  `/mnt/disk2/Developments/warp-suite/kits/warpui-kit-markdown/src/editor/element.rs`;
  `frame::build` in `editor/frame.rs` is the geometry it feeds. No kit file or
  `Cargo.toml` changes.
- `src/ui/notes/editor.rs`, `NotesPage::render_status_bar` — the `strip` div at
  lines 711-733: add `.px(px(theme::scaled(shell::DETAIL_PADDING)))`.
- `tests/notes_probe.rs` — add the new `#[gpui::test]`; helpers already there:
  `open_page_sized`, `temp_home`, `bounds`, `page.editor_handle()`,
  `LiveEditorState::range_to_bounds`, and the `note-pin-toggle` selector.
- Do not touch `src/ui/settings.rs` or the kit's `READING_WIDTH` constant.

## Done when

- `cargo test -p warp-notes --test notes_probe the_note_body_and_text_spread_across_the_detail_pane`
  passes, and that test asserts all of:
  - with a 1700×1000 window and a long single-paragraph note open,
    `bounds(cx, "notes-editor-body")` has the same origin x and width as
    `bounds(cx, "notes-editor-column")` (within 0.5 px);
  - the caret bounds at byte 0 share x with `bounds(cx, "note-pin-toggle")`
    within 1 px (the shared `DETAIL_PADDING` left inset);
  - walking the paragraph's byte offsets on the first visual row, the last caret
    on that row is within `3. * theme::font_note()` of the body's right edge, and
    the row's span exceeds 75% of the body width (the old 700/760 px measure
    leaves hundreds of px).
- `cargo test -p warp-notes` passes (no existing probe regressions).
- `cargo fmt --all --check` and
  `cargo clippy --locked --all-targets -- -D warnings` pass.
- The status strip's padding change is present (reviewed in the diff; the probe
  does not read child-text bounds).
