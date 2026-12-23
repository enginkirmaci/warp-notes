---
verdict: ready
---

# Review — task 03: Copy as Markdown, menu lifecycle, and docs

Reviewed `git diff main...HEAD` (`c92ede8`) against the task's acceptance criteria and `spec.md`.

## Checked

- **Spec / Done when:** `image-menu-copy-markdown` is always rendered by `render_image_menu` and `copy_menu_markdown` writes the stored exact source slice via `ClipboardItem::new_string`, closes the menu and posts the Info notice `copied as Markdown`, without reading the file. `image-menu-copy-image` is only rendered when `menu.path` is present.
- **Lifecycle:** Escape in `src/ui/notes.rs:1358` closes the menu and restores editor focus/selection via `close_image_menu`; left/right outside presses hit the scrim and close it; note/tab/section switches, editor revision or selection changes, and modal overlays drop the menu through `image_menu_current` and the `Render` integration at `src/ui/notes.rs:1505`; a non-image right press clears stale `image_menu` in the `#notes-live` capture handler (`src/ui/notes/editor.rs:1326`).
- **Remote/missing sources:** `resolve_image_path` rejects `http(s)` and unresolved local files, so `image_target_at` returns `None`, the app does not claim the press, and the kit editor menu remains available.
- **Docs:** `README.md` names Copy as image / Copy as Markdown for rendered local images, and `AGENTS.md` records the app-owned `#notes-live` contract, local-only rule, kit-menu fallback, and selectors.
- **Tests:** `image_menu_copies_markdown_and_closes_on_navigation_and_escape` exercises the Markdown row, exact clipboard string and notice, Escape focus/selection, caret move close, outside left/right close, section switch without copying, and remote/missing images keeping `kbd:ctrl-c`. Existing block/inline/revealed image probes remain present and pass.

## Verified

- `cargo test -p warp-notes --test notes_probe image_menu_copies_markdown_and_closes_on_navigation_and_escape` — passed.
- `cargo test --locked` — passed (218 `notes_probe` tests plus other targets).
- `cargo fmt --all --check` and `cargo clippy --locked --all-targets -- -D warnings` — passed.

No fixes needed; no remaining findings for this task.
