# Summary — Persist and restore open tabs across app restarts

**Issue:** `birden-fazla-acik-tablar-uygulama-yeniden-acilin`  
**Workflow:** `feature-flow` revision 2
**Risk:** medium — replaces an explicitly documented contract ("tabs are per window and not persisted", roadmap D1) in a shared `UiPrefs` file that multiple windows overwrite last-writer-wins; caught by `UiPrefs` unit tests, headless relaunch probes in `tests/notes_probe.rs`, and the flow's version/fmt/clippy/test gates.

## Tasks

| # | Task | Status | Merged | Branch |
| --- | --- | --- | --- | --- |
| 01 | Persist open tab strip and restore it on relaunch | resolved | `7da8c81f` | `agent/01-persist-open-tab-strip-and-restore-it-on-rela` |

## Files changed

| File | Added | Removed | Tasks |
| --- | ---: | ---: | --- |
| AGENTS.md | 9 | 4 | 01 |
| README.md | 2 | 1 | 01 |
| src/ui/notes.rs | 10 | 5 | 01 |
| src/ui/notes/probe.rs | 11 | 0 | 01 |
| src/ui/notes/store.rs | 1 | 0 | 01 |
| src/ui/notes/tabs.rs | 73 | 0 | 01 |
| src/ui/notes/trash.rs | 1 | 0 | 01 |
| src/ui_prefs.rs | 30 | 0 | 01 |
| tests/notes_probe.rs | 370 | 1 | 01 |

## Gates

| Step | Task | Attempt | Outcome | Exit | Duration (ms) | Command |
| --- | --- | ---: | --- | ---: | ---: | --- |
| bump | — | 1 | passed | 0 | 501 | `python3 scripts/bump.py` |
| format | 01 | 1 | passed | 0 | 300 | `export PATH="$HOME/.cargo/bin:$PATH"; cargo fmt --all --check` |
| lint | 01 | 1 | passed | 0 | 250 | `export PATH="$HOME/.cargo/bin:$PATH"; cargo clippy --locked --all-targets -- -D warnings` |
| test | 01 | 1 | passed | 0 | 19831 | `export PATH="$HOME/.cargo/bin:$PATH"; cargo test --locked` |
| version | 01 | 1 | passed | 0 | 50 | `python3 scripts/version.py check` |

## Reviews

| Artifact | Verdict |
| --- | --- |
| `review-01.md` | ready |

## Repairs

No repairs were recorded.

## Questions

| Artifact | Asked by | State | Answer |
| --- | --- | --- | --- |
| `questions/01.md` | approve-plan | consumed | yes |
| `questions/02.md` | approve-result | consumed | yes |

## Attempts

| Step | Task | Attempts | Outcomes |
| --- | --- | ---: | --- |
| analyze | — | 1 | done |
| approve-plan | — | 1 | waiting, done |
| code | 01 | 1 | done |
| version | 01 | 1 | passed |
| format | 01 | 1 | passed |
| lint | 01 | 1 | passed |
| test | 01 | 1 | passed |
| review | 01 | 1 | done |
| bump | — | 1 | passed |
| merge | 01 | 1 | merged |
| summary | — | 1 | done |
| approve-result | — | 1 | waiting, done |

## Open items

None.
