# Summary — Copy rendered Markdown images as images

Workflow `implement` revision 2 completed all four tasks; every gate (version, fmt, clippy, test) passed and all four branches merged locally. Run status is still `running` at the `summary` step.

## What landed

- **01 — Image context menu with Copy as image for block images** (`0a552f9937fdb91e924132a0255fe89412327ee5`): right-clicking a rendered local block image opens an app-owned `image-menu` (instead of the kit text menu) with `Copy as image`, which writes the source file's bytes and format to the GPUI clipboard and shows `copied image`. Non-image right-clicks keep the kit editor menu.
- **02 — Inline and source-revealed image targets** (`d124dd3dbc8e38ca00dccd16bbe2c95c25615a84`): the same image menu now also opens for inline images (including inside lists and quotes) and for images whose Markdown source is revealed by the caret/selection, with hit-testing matching the kit's reveal and layout rules.
- **03 — Copy as Markdown, menu lifecycle, and docs** (`89e2b6138f337c81ec86af3695a9e4d50ce3881e`): the menu adds `Copy as Markdown` (exact source slice, including `![[embed]]`), `Copy as image` is withheld when no local file resolves, the menu closes on Escape, outside press, note/tab/section switch, edit/caret move, or modal, and remote/missing images fall back to the kit menu. README and AGENTS record the contract.
- **04 — Linux system clipboard bridge for copied images** (`804832ba9b1aa169769951aa49de8bac0bd24e46`): outside tests on Linux, `write_image` additionally pipes the same bytes to `wl-copy --type <mime>` (Wayland) or `xclip -selection clipboard -t <mime>` (X11) on a detached, non-fatal thread, so a copied image can be pasted into other apps.

## What did not land, and why

Nothing blocked. All four tasks resolved and merged. One merge conflict on task 04 (`Cargo.lock`, `Cargo.toml`, `version.toml`, incidental pre-commit version bump) was resolved by keeping `main`'s version side.

## What needs a person

A few judgement calls / deviations were taken by the run and reviewers:

- **App-owned menu instead of kit extension.** The editable context menu lives in the pinned `warpui-kit-markdown`, which has no editable host-menu hook and is out of scope for this single-repo run. The app captures right-presses over rendered local images on `#notes-live`; this was in `spec.md` and approved at `approve-plan`.
- **Image size syntax in probes.** The pinned kit parses dimensions as `![alt|WxH](src)`. The task texts' literal `![alt](src|W|H)` is not rendered as an image by the kit, so the probes use the kit's actual syntax.
- **`get_asset` instead of `use_asset`.** `use_asset` asserts paint/prepaint phase in this GPUI revision when called from a mouse handler; hit-testing reads the already loaded asset via `window.get_asset`.
- **Task 04 version bump discarded in conflict resolution.** Task 04's incidental `0.1.74` bump was dropped in favour of `main`'s `0.1.75`; later task 03 bumped to `0.1.76`. Worth a glance before release if version numbering matters.

## What to look at first

- `src/ui/notes/image_menu.rs` — path resolution, rendered-image hit-testing (block/inline/revealed), menu model/staleness, and copy actions.
- `src/ui/notes/editor.rs` (around `render_editor` `#notes-live`) — bounds capture and the right-press capture handler, including stale-menu cleanup on misses.
- `src/image_clipboard.rs` — extension/MIME mapping, GPUI clipboard write, and the Linux `wl-copy`/`xclip` detached bridge.

## What was left undone

- Out of scope by spec: changing `warpui-kit-markdown`, remote `http(s)`/`data:` image copying (these keep the kit menu), transcoding between formats, saving/opening/dragging images or editing Markdown from the menu, and the note-row/command-palette export rows.
- `review-02` added end-to-end probes for revealed inline images and inline images inside lists/quotes beyond the task's minimum; all image probes, `cargo fmt --all --check`, `cargo clippy --locked --all-targets -- -D warnings`, and `cargo test --locked` passed on every task. No known test gaps remain in the folder.
