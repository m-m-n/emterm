# Verification Document: mux-alt-screen-input-mode-restore

## Overview
**Feature**: mux-alt-screen-input-mode-restore / **SPEC.md**: `feature-docs/mux-alt-screen-input-mode-restore/SPEC.md` / **Task plan**: `feature-docs/mux-alt-screen-input-mode-restore/tasks/task0001.md`

Every command runs from the integration worktree root.

## Build Verification
- Command: `CARGO_TARGET_DIR=src-tauri/target cargo check --manifest-path src-tauri/Cargo.toml`
- Expected: exit code 0

## Test Verification
- Command: `CARGO_TARGET_DIR=src-tauri/target cargo test --manifest-path src-tauri/Cargo.toml --lib`
- Expected: no new failure compared with base_commit. The command runs once; TS-1 to TS-7 are read from this run.

### Test Scenarios from SPEC.md

| ID | Scenario | Expected Result | Test Type |
|----|----------|-----------------|-----------|
| TS-1 | Pane snapshot request of an alt-screen pane with input modes, replayed into term_core and a vt100 parser | All enabled modes are enabled, each read as "How each mode is read" states | Integration |
| TS-2 | Both reattach dumps of the same pane, replayed into term_core and a vt100 parser | Same as TS-1 | Integration |
| TS-3 | Replacement data of the return from hidden, replayed into term_core and a vt100 parser | Same as TS-1 | Integration |
| TS-4 | Hot-upgrade capture, restore, then a snapshot replayed into term_core and a vt100 parser | Same as TS-1 | Integration |
| TS-5 | Snapshot of a pane with input modes, then of a pane without, replayed into the same term_core and vt100 parser | All these modes are disabled after the second one, each read as "How each mode is read" states | Integration |
| TS-6 | 1000, 1002 and 1003, each enabled alone | Only that mouse reporting mode is enabled | Unit |
| TS-7 | Alt-screen dumps with and without OSC 8 links and input modes, and main-screen dumps | Today's dump followed by the input-mode sequences; the main-screen dump is unchanged | Unit |
| TS-8 | The test command above and the check without default features, once each | No new failure compared with base_commit; the check exits 0 | Integration |

How each mode is read in TS-1 to TS-5 (AC-1 of SPEC.md):

- Mouse reporting modes, the 1006 encoding and bracketed paste: the modes of term_core
- Application cursor: the mode action that term_core returns from the replay
- Application keypad: the state of a vt100 parser fed the same bytes, because term_core does not handle this mode

Command of TS-8 besides the test command:

- `CARGO_TARGET_DIR=src-tauri/target cargo check --manifest-path src-tauri/Cargo.toml --no-default-features`

## Code Quality Verification
- No format command is configured. Only the changed files are formatted.

## SPEC.md Compliance

| Requirement | Tasks | Verification |
|-------------|-------|--------------|
| FR1 | task0001 | TS-1 |
| FR2 | task0001 | TS-2 |
| FR3 | task0001 | TS-3 |
| FR4 | task0001 | TS-4 |
| FR5 | task0001 | TS-1, TS-2, TS-3, TS-4, TS-6 |
| FR6 | task0001 | TS-5 |
| FR7 | task0001 | TS-7 |
| NFR1 | task0001 | TS-8 |

## E2E Testing
There is no existing E2E test and no E2E command.

## Manual Testing (human check, listed in the pull request)
The unattended run does not perform these steps and does not wait for them.

- [ ] With a release build and a restarted daemon, open Claude Code in its fullscreen display, switch to another mux window and back, and turn the mouse wheel over the conversation: the conversation scrolls and the input history does not appear.
- [ ] Do the same after detach and attach.
