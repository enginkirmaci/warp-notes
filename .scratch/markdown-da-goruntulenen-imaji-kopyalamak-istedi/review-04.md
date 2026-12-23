---
verdict: ready
---

# Review — Task 04: Linux system clipboard bridge for copied images

Reviewed `git diff main...HEAD` (commit `5a4208b`) against
`issues/04-linux-system-clipboard-bridge.md` and `spec.md`. The attached
screenshot confirms the original request and has no bearing on this task's
external clipboard path.

## What I checked

- **Spec / Done when**
  - `src/image_clipboard.rs`: `clipboard_offer_command(format, wayland, x11)`
    is pure and selects `wl-copy --type <mime>` when Wayland is set (even when
    both session variables are present), else `xclip -selection clipboard -t
    <mime>` for X11, else `None`. The MIME comes from gpui's
    `ImageFormat::mime_type()` (`image/png`, `image/jpeg`, etc.).
  - `write_image` keeps the `cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(...)))`
    write first on every platform, then on Linux outside tests (`!cx.is_test()`)
    computes the session from non-empty `WAYLAND_DISPLAY` / `DISPLAY` and hands
    a clone of the same bytes to the helper. Non-Linux targets and tests spawn
    nothing (`#[cfg(target_os = "linux")]` plus `cx.is_test()`).
  - `spawn_clipboard_offer` spawns with `stdin(Stdio::piped())`, `stdout`/
    `stderr(Stdio::null())`; a failed spawn logs `tracing::warn!` and returns
    without touching the GPUI clipboard. On success a detached thread writes the
    bytes, closes stdin (dropping it before `wait()`), and reaps the child with
    `child.wait()`, logging non-zero exits, wait failures, or write errors.
    Nothing on this path can fail the copy action.
  - Unit tests cover Wayland PNG/JPEG (and Wayland precedence), X11 PNG, and no
    session (PNG and JPEG); `format_for_path`'s existing extension tests remain.
  - `src/ui/notes/image_menu.rs` still calls `image_clipboard::write_image`, and
    no new crate was added.
- **Standards**: helper lives in the existing module (`src/lib.rs` already
  exports `image_clipboard`), error paths log through the existing `tracing`
  dependency, and the pre-commit version bump (`0.1.73` → `0.1.74`) is the
  repository's normal convention.
- **Verification run**
  - `cargo test --locked -p warp-notes --lib image_clipboard` — 5 passed.
  - `cargo test --locked` — full suite passes (lib tests, 215 notes probes,
    about/family/theme/version probes, doc tests).
  - `cargo fmt --all --check` — clean.
  - `cargo clippy --locked --all-targets -- -D warnings` — clean.

## What I fixed

Nothing. No defects found to commit on the branch.

## What remains

Nothing blocking this task.
