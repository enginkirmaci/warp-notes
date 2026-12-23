---
step: clippy
task: 04
kind: gate
attempt: 1
outcome: passed
started: 2026-12-23T19:43:19Z
finished: 2026-12-23T19:43:22Z
duration_ms: 3003
command: cargo clippy --locked --all-targets -- -D warnings
exit_code: 0
---
# Step evidence: clippy · task 04

Attempt 1 · passed · 3003 ms

Command: cargo clippy --locked --all-targets -- -D warnings

Exit code: 0

## Output (last 20 lines)

https://doc.rust-lang.org/cargo/reference/overriding-dependencies.html

warning: path override for crate `warpui-kit-markdown` has altered the original list of
dependencies; the dependency on `warpui-kit-core` was either added or
modified to not match the previously resolved version

This is currently allowed but is known to produce buggy behavior with spurious
recompiles and changes to the crate graph. Path overrides unfortunately were
never intended to support this feature, so for now this message is just a
warning. In the future, however, this message will become a hard error.

To change the dependency graph via an override it's recommended to use the
`[patch]` feature of Cargo instead of the path override feature. This is
documented online at the url below for more information.

https://doc.rust-lang.org/cargo/reference/overriding-dependencies.html

    Blocking waiting for file lock on package cache
   Compiling warp-notes v0.1.74 (/mnt/disk2/Developments/warp-notes/.worktrees/agent-04-linux-system-clipboard-bridge-for-copie)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 2.91s
