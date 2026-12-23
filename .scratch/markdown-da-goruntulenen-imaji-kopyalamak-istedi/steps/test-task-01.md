---
step: test
task: 01
kind: gate
attempt: 1
outcome: passed
started: 2026-12-23T19:31:56Z
finished: 2026-12-23T19:32:22Z
duration_ms: 26084
command: cargo test --locked
exit_code: 0
---
# Step evidence: test · task 01

Attempt 1 · passed · 26084 ms

Command: cargo test --locked

Exit code: 0

## Output (last 20 lines)

running 1 test
test accent_follows_the_live_ramp ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s

     Running tests/version_probe.rs (target/debug/build/warp-notes/b78d97846a907154/out/version_probe-b78d97846a907154)

running 3 tests
test version_answers_with_the_support_line ... ok
test a_non_utf8_argument_does_not_panic_the_version_check ... ok
test the_short_flag_is_the_same_answer ... ok

test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s

   Doc-tests warp_notes

running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
