---
step: test
task: 03
kind: gate
attempt: 1
outcome: passed
started: 2026-12-23T19:59:16Z
finished: 2026-12-23T19:59:44Z
duration_ms: 27688
command: cargo test --locked
exit_code: 0
---
# Step evidence: test · task 03

Attempt 1 · passed · 27688 ms

Command: cargo test --locked

Exit code: 0

## Output (last 20 lines)

running 1 test
test accent_follows_the_live_ramp ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s

     Running tests/version_probe.rs (target/debug/build/warp-notes/958ed72a5a4f0a13/out/version_probe-958ed72a5a4f0a13)

running 3 tests
test a_non_utf8_argument_does_not_panic_the_version_check ... ok
test version_answers_with_the_support_line ... ok
test the_short_flag_is_the_same_answer ... ok

test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s

   Doc-tests warp_notes

running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
