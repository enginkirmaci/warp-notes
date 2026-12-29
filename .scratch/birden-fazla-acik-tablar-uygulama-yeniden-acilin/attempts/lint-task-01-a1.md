---
step: lint
task: 01
kind: gate
attempt: 1
round: 1
outcome: passed
started: 2026-12-29T06:11:33Z
finished: 2026-12-29T06:11:33Z
duration_ms: 250
command: export PATH="$HOME/.cargo/bin:$PATH"; cargo clippy --locked --all-targets -- -D warnings
exit_code: 0
output_log: attempts/lint-task-01-a1-gate.log
---
# Step evidence: lint · task 01

Attempt 1 · round 1 · passed · 250 ms

Command: export PATH="$HOME/.cargo/bin:$PATH"; cargo clippy --locked --all-targets -- -D warnings

Exit code: 0

## Output (last 20 lines)

documented online at the url below for more information.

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

    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.17s
