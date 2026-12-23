# 04: Linux system clipboard bridge for copied images

**Status:** resolved
**Category:** enhancement
**Blocked by:** 01
**Base:** 9f216bb4c5c14cb5612127556f1ddf8b54f1855e
**Branch:** agent/04-linux-system-clipboard-bridge-for-copied-imag
**Merged:** 804832ba9b1aa169769951aa49de8bac0bd24e46

## What to build

Make `Copy as image` usable from other apps on Linux, where GPUI's `write_to_clipboard` (gpui-fast-linux) advertises only text MIME types and never publishes an image MIME offer:

- Extend `src/image_clipboard.rs`:
  - `write_image` keeps writing `ClipboardItem::new_image` to GPUI first (in-app paste, probes, Windows/macOS/Web work unchanged).
  - Outside tests (`!cx.is_test()`), on Linux desktop sessions, additionally hand the same bytes to the session clipboard tool without blocking the UI:
    - Wayland (`WAYLAND_DISPLAY` non-empty): `wl-copy --type <format.mime_type()>`;
    - X11 (`DISPLAY` non-empty, no Wayland): `xclip -selection clipboard -t <format.mime_type()>`;
    - no session variables: do nothing.
  - Spawn the helper with piped stdin, closed stdout/stderr, write the bytes on a detached thread, and reap the child there; a missing/failed helper is logged with `tracing::warn!` and never fails the copy action or replaces the GPUI clipboard.
  - Keep the command selection and env check pure: a small `clipboard_offer_command(format, wayland, x11) -> Option<(String, Vec<String>)>` helper (or equivalent) so it is unit-testable without touching the real session.
- Do not add a new crate and do not shell out on Windows/macOS or under `cx.is_test()`.

## Where it lives

- `src/image_clipboard.rs` — command chooser, env check, detached spawn/pipe helper, `write_image` extension; keep `format_for_path` and its tests from task 01.
- Unit tests in `src/image_clipboard.rs` for command selection and MIME mapping (Wayland PNG/JPEG, X11 PNG, no session).
- No changes to `src/ui/notes/image_menu.rs` expected: its copy action already calls `image_clipboard::write_image`.

## Done when

- `cargo test -p warp-notes image_clipboard` passes, including unit tests asserting:
  - Wayland selects `wl-copy` with `--type image/png` for `ImageFormat::Png` (and the matching MIME for another format such as JPEG);
  - X11 with no Wayland selects `xclip` with `-selection clipboard -t image/png`;
  - neither session returns no helper;
  - the existing extension-table test still passes.
- The headless probes from tasks 01–03 still read the `ClipboardEntry::Image` written through GPUI (`cx.is_test()` skips the external helper, so no process is spawned in tests).
- `cargo fmt --all --check`, `cargo clippy --locked --all-targets -- -D warnings`, and `cargo test --locked` pass.
