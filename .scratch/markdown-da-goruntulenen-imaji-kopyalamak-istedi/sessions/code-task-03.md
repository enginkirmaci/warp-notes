---
session: ses_d5b8bb8d6ffePh7nGJhnabKtrp
harness: opencode-v2
step: code
task: 03
attempt: 1
status: done
updated: 2026-12-23T19:59:13Z
---
# Session: code

Implemented task 03 and committed it on `agent/03-copy-as-markdown-menu-lifecycle-and-docs`.

**Commit:** `c92ede8 feat(notes): copy image as Markdown and finish image menu lifecycle`

### Files changed
- `src/ui/notes/image_menu.rs`
  - Added `Copy as Markdown` (`image-menu-copy-markdown`) writing the exact source slice as a string clipboard item, closing the menu, and showing `copied as Markdown`.
  - `Copy as image` is gated on a resolved local file path; the model now carries the tab and selection as well.
  - Menu staleness checks now cover section, note, tab, revision, selection, and source slice.
  - Card stops right-mouse propagation so only outside presses hit the scrim.
- `src/ui/notes/editor.rs`
  - Right press on non-image content clears a stale `image_menu` and falls through to the kit editor menu.
- `README.md` — editor feature bullet mentions right-click `Copy as image` / `Copy as Markdown`.
- `AGENTS.md` — added the app-specific image context menu contract.
- `tests/notes_probe.rs` — added `image_menu_copies_markdown_and_closes_on_navigation_and_escape`.
- `Cargo.toml`, `Cargo.lock`, `version.toml` — bumped automatically by the repository’s pre-commit hook (`0.1.75 -> 0.1.76`).

### Verification
- `cargo fmt --all --check` — passed
- `cargo clippy --locked --all-targets -- -D warnings` — passed
- New lifecycle probe — passed
- Existing image probes — passed
- `cargo test --locked` — all passed (106 unit tests, 218 notes probes, plus other probes)

Reviewer should look first at the `ImageMenu` staleness fields and the capture-handler miss cleanup in `editor.rs`, then the new lifecycle probe.
