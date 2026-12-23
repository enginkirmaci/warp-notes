---
verdict: ready
---

# Review — Task 02: Inline and source-revealed image targets

Reviewed `git diff main...HEAD` (commits `7b32659` and the review fix
`1e0e71d`) against `issues/02-inline-and-revealed-images.md` and `spec.md`.

## What I checked

- **Spec / Done when**
  - `src/ui/notes/image_menu.rs`: `image_target_at` now scans every
    `InlineObjectKind::Image` object in every parsed line, not just whole-line
    `Paragraph` images. `resolve_image_path` and the `get_asset` loadability
    check still skip remote, missing, and undecodable images.
  - Block vs inline is decided with the kit's whole-trimmed-line rule; inline
    objects use `range_to_bounds`. Unrevealed inline images use the bounds
    horizontal extent and bottom-align to the row's bottom edge
    (`bounds_y + bounds_h - height`), matching the kit's
    `paint_box_text`/`shape_box` layout. Revealed inline images move right of
    the revealed source text (`bounds_x + bounds_w`) at the fitted size.
  - `selection_touches` mirrors the kit's `Reveal::touches` inclusive rule;
    reveal is gated on `focus_handle().is_focused(window)` like the kit's
    `Reveal.selection`. Revealed block images offset below the source caret
    bounds (`bounds_y + bounds_h`), and the shared `object_rect` helper is unit
    tested for block, inline, revealed inline, and revealed block geometry.
  - The menu still records note, revision, source range, markdown slice, path,
    and anchor; `image_menu_current` remains the task 01/task 03 boundary
    check (`note`, `revision`, `range` slice) in the root Render path.
  - `tests/notes_probe.rs`: `right_clicking_an_inline_image_opens_its_menu`
    derives the rendered centre from `range_to_bounds` and the `|80x40` size,
    asserts `image-menu`, `image-menu-copy-image`, absence of `kbd:ctrl-c`,
    exact PNG bytes/format, menu close, `copied image` notice, and that
    surrounding text still opens the kit menu.
  - `right_clicking_a_revealed_image_opens_its_menu` places the caret inside
    the block image's markdown line, clicks below the source line, asserts the
    image menu and copies the PNG bytes. The earlier
    `right_clicking_a_rendered_block_image_copies_it` is unchanged.
- **Verification run**
  - `cargo test --locked -p warp-notes --test notes_probe right_clicking_` —
    3 passed.
  - `cargo fmt --all --check` — clean.
  - `cargo clippy --locked --all-targets -- -D warnings` — clean.
  - `cargo test --locked` — full suite passes (217 notes probes plus the other
    probes and lib tests).

## What I fixed (commit `1e0e71d`)

- `src/ui/notes/image_menu.rs`: updated the module doc comment that still said
  the interception only covered block images.
- `tests/notes_probe.rs`:
  - The revealed-block probe clicked at `image_top + 60`, which also fell
    inside the old caret-top rectangle (`source_top..source_top + 120`), so it
    would not have failed if the reveal offset regressed. It now clicks near
    the lower part of the picture (`image_top + 108`), outside a caret-top
    rectangle.
  - Added end-to-end coverage for a source-revealed inline image (clicking to
    the right of its revealed source opens the menu and copies) and for inline
    images inside a list item and a quote, matching the task's "including
    inside lists and quotes" requirement.

## What remains

Nothing blocking this task. Selection-change dismissal and the second
`Copy as Markdown` row/lifecycle/docs are explicitly task 03's scope, and the
Linux clipboard bridge is task 04's.
