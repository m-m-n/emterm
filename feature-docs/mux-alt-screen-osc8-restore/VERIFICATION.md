# Verification Document: mux-alt-screen-osc8-restore

## Overview
**Feature**: mux-alt-screen-osc8-restore / **SPEC.md**: `feature-docs/mux-alt-screen-osc8-restore/SPEC.md` / **Task plans**: `feature-docs/mux-alt-screen-osc8-restore/tasks/task0001.md`, `feature-docs/mux-alt-screen-osc8-restore/tasks/task0002.md`

Every command runs from the integration worktree root.

## Build Verification
- Command: `CARGO_TARGET_DIR=src-tauri/target cargo check --manifest-path src-tauri/Cargo.toml`
- Expected: exit code 0

## Test Verification
- Command: `CARGO_TARGET_DIR=src-tauri/target cargo test --manifest-path src-tauri/Cargo.toml --lib`
- Expected: no new failure compared with base_commit. The command runs once; TS-1 to TS-10, TS-12 and TS-13 are read from this run.

### Test Scenarios from SPEC.md

| ID | Scenario | Expected Result | Test Type |
|----|----------|-----------------|-----------|
| TS-1 | Pane snapshot request of an alt-screen pane with links, replayed into term_core | Linked cells keep URI and id; other cells have no link | Integration |
| TS-2 | Reattach snapshot of the same pane, replayed into term_core | Same as TS-1 | Integration |
| TS-3 | Replacement data of the return from hidden, replayed into term_core | Same as TS-1 | Integration |
| TS-4 | Hot-upgrade capture, restore, then a snapshot replayed into term_core | Same as TS-1 | Integration |
| TS-5 | Annotated dumps with OSC 8 removed: colours, attributes, wide characters, pending wrap, cursor positions | Byte-identical to the formatted contents | Unit |
| TS-6 | Dump of a pane that never received OSC 8 | Byte-identical to the formatted contents | Unit |
| TS-7 | Every operation of FR5, and the same output split at every byte position | Each cell has the expected URI and id; the split does not change the dump | Unit |
| TS-8 | A character written after the replayed dump, with the link open and with it closed | Its link state matches the original terminal | Unit |
| TS-9 | Injected tracker panic, then mode 47, mode 1049 and RIS (TM-3) | Main parser output and titles stay correct; plain dump until mode 1049 or RIS; links afterwards; no URI in the warning | Unit |
| TS-10 | Inputs over each NFR1 limit and links with control characters (TM-1, TM-2) | No link from them in any dump; plain dump over the size limit; unused links leave the table | Unit |
| TS-11 | The test command above, the check without default features and the Windows cross-check, once each | No new failure compared with base_commit; both checks exit 0 | Integration |
| TS-12 | OSC 8 cut by CAN or SUB in the URI and before the second separator, CAN and SUB outside an OSC, and the same output split at every byte position (TM-1) | A link cut in the URI is not tracked, is in no dump and closes the open link; a cut before the second separator changes no link; later links are tracked; the split does not change the dump | Unit |
| TS-13 | A few links shown and closed, then erased, overwritten, scrolled off, cleared by RIS or mode 1049, cut off by a resize, or lost to a tracker recovery, with no further OSC 8 (TM-2) | The tracked link count is 0; it is not 0 while a link is open or while the grid retained through mode 47 has links; a removed link's number does not connect old cells to a new link; at most one sweep per chunk or resize besides the size-triggered one | Unit |

Commands of TS-11 besides the test command:

- `CARGO_TARGET_DIR=src-tauri/target cargo check --manifest-path src-tauri/Cargo.toml --no-default-features`
- `CARGO_TARGET_DIR=src-tauri/target-win cargo xwin check --manifest-path src-tauri/Cargo.toml --target x86_64-pc-windows-msvc`

## Code Quality Verification
- No format command is configured. Only the changed files are formatted.

## SPEC.md Compliance

| Requirement | Tasks | Verification |
|-------------|-------|--------------|
| FR1 | task0001 | TS-1 |
| FR2 | task0001 | TS-2 |
| FR3 | task0001 | TS-3 |
| FR4 | task0001 | TS-4 |
| FR5 | task0001 | TS-1, TS-2, TS-3, TS-4, TS-7 |
| FR6 | task0001 | TS-5, TS-6 |
| FR7 | task0001 | TS-8 |
| FR8 | task0001 | TS-9, TS-10 |
| NFR1 | task0001, task0002 | TS-10, TS-12, TS-13 |
| NFR2 | task0001 | TS-9 |
| NFR3 | task0001, task0002 | TS-11 |

## E2E Testing
There is no existing E2E test and no E2E command.

## Manual Testing (human check, listed in the pull request)
The unattended run does not perform these steps and does not wait for them.

- [ ] With a release build and a restarted daemon, open an alt-screen application that prints OSC 8 links, switch to another mux window and back, and click a link.
- [ ] Do the same after detach and attach.

## Security Verification

| Mitigation | Verification |
|------------|--------------|
| TM-1 | TS-10, TS-12 |
| TM-2 | TS-10, TS-13 |
| TM-3 | TS-9 |
