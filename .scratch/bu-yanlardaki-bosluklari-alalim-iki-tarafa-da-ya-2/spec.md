# Let the note editor fill the detail pane

**Risk:** low — layout-only in one app surface; no store data, launch contract, or cross-app interface moves, and one commit reverts it. The new width probe plus the existing headless suite and the fmt/clippy gates catch a wrong cut.

## Problem

The attached screenshot (`attachments/paste-20261220-123911-0e37.png`) shows a note
open in warp-notes with wide empty bands on both sides of the note text, ringed
in red. The request is: *"Bu yanlardaki boşlukları alalım. İki tarafa da yayılacak
şekilde olsun."* — remove those side gaps and let the content spread to both
sides.

## Today

The detail pane already spans the window, and the note head (star, title, path,
format bar) spans the pane with its content inset by `shell::DETAIL_PADDING`
(24 px, scaled). The body below it is narrowed by two stacked caps:

- `NotesPage::render_body` (`src/ui/notes/titlebar/body.rs:34-53`) gives
  `#notes-editor-body` `.max_w(px(theme::scaled(shell::READING_WIDTH)))`
  (760 px) and `.mx_auto()`, centring the whole body — live editor, find bar,
  conflict bar, status strip — in the detail pane. On a wide window the red
  bands are those centring gutters.
- `NotesPage::editor_element` (`src/ui/notes/editor.rs:938-945`) builds
  `LiveEditor` without overriding the kit defaults: a readable column of
  `43.75 em` (700 px at 16 px note text) with `2 em` side margins, centred inside
  the element (`kits/warpui-kit-markdown/src/editor/frame.rs`, `frame::build`).
  That would leave a second centred measure even after the body cap goes.

The status strip (`render_status_bar`, `src/ui/notes/editor.rs:711-733`) has no
horizontal padding of its own, so it inherits the body's centred inset today.

## Change

1. **Fill the pane.** In `render_body`, remove
   `.max_w(px(theme::scaled(shell::READING_WIDTH)))` and `.mx_auto()` from
   `notes-editor-body` (and correct the stale "reading measure" comment at line
   29). The body then has the same origin x and width as `notes-editor-column`.
2. **Spread the text column.** In `editor_element`, add `.unbounded_column()`
   and `.margin_x_em(1.5)` to the `LiveEditor` builder. Both methods already
   exist on the pinned kit tag `kits-v0.2.203`
   (`warpui_kit_markdown::LiveEditor`), so no kit change or pin bump.
   `unbounded_column()` drops the 700 px measure; `1.5 em` at `font_note`
   (16 px × text factor) equals `shell::DETAIL_PADDING` (24 px × text factor),
   so the text column starts under the head's star/title and ends at the
   mirrored right inset.
3. **Keep the status strip aligned.** Add
   `.px(px(theme::scaled(shell::DETAIL_PADDING)))` to `strip` in
   `render_status_bar`, so its left count and right `Ln, Col` keep the same
   24 px gutter instead of moving flush to the pane edges.
4. **Prove it with a probe.** Add one headless test in `tests/notes_probe.rs` on
   a 1700×1000 window with a long single-paragraph note: `notes-editor-body`
   matches `notes-editor-column` in x and width; the caret at text offset 0
   shares x with `note-pin-toggle` (the `DETAIL_PADDING` left inset); and the
   last caret on the paragraph's first visual row is within 3 em of the body's
   right edge, so the row spans the pane instead of the old measure.

Two gutters were plausible. Keeping the kit's default `2 em` (32 px) would leave
the body text 8 px inside the head's 24 px gutter; running text flush to the
pane edge would remove all breathing room and let words touch the splitter and
window edge. Matching the head's `DETAIL_PADDING` on both sides is the choice:
one left edge for the whole detail column, symmetric on the right, scaling with
the text factor like the head.

## Acceptance criteria

- On a wide window (1700×1000), `notes-editor-body` reports the same origin x and
  width as `notes-editor-column` — no centred max-width box.
- The first note character's caret sits at the same x as `note-pin-toggle`
  (within 1 px), and the last caret on the first visual row of a long paragraph
  is within 3 em of `notes-editor-body`'s right edge; the row spans the pane on
  both sides instead of stopping at 700/760 px.
- The status strip carries the same `DETAIL_PADDING` horizontal inset as the
  head and body text; no text touches the pane edge.
- `cargo fmt --all --check`, `cargo clippy --locked --all-targets -- -D warnings`,
  and `cargo test --locked` pass.

## Tasks

| # | Task | Size | Blocked by | Done when |
| --- | --- | --- | --- | --- |
| 01 | Fill the detail pane with the note body and text column | M | — | `cargo test -p warp-notes --test notes_probe the_note_body_and_text_spread_across_the_detail_pane` passes; fmt/clippy/test gates pass |

## Out of scope

- Read-only markdown surfaces — the recovery preview card, the About licence and
  other card renders — keep their card-bounded readable measure.
- Settings/About page layout and the other `shell::READING_WIDTH` uses there.
- Kit default changes, a new kit pin, or a new preference/constant.
- Vertical spacing, typography, and README/screenshot art.

## Open questions

None.
