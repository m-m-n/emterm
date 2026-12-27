# Threat Model: mux-alt-screen-osc8-restore

## Verdict
threats-identified

## Rationale
The feature reads OSC 8 content from the output of the program in a pane, keeps it in the daemon and writes it into the byte stream sent to the client. That output can come from a remote host or from a file that a program prints. The domains concurrency and input-handling set a deep analysis. The other inputs (window size, hot-upgrade document) keep their existing handling.

## Trust Boundaries

### TB-1: Pane output to the daemon's link state and the client's snapshot
Crossing: OSC 8 parameters and URI, from the pane's program to the daemon, and from the daemon to the client as part of a snapshot
Supplied by: the program running in the pane, including remote hosts and printed files
Boundary files: `src-tauri/src/mux/session/pane/link_shadow.rs`, `src-tauri/src/mux/session/pane/handles.rs`
Depth: deep (concurrency, input-handling)

| STRIDE category | Threat | Mitigation ID | Mitigation | Implemented by | Verified by |
|---|---|---|---|---|---|
| Tampering | A URI with control characters ends the OSC 8 early when it is written into the dump, and its rest runs as control sequences on the client (FR6, NFR1) | TM-1 | Links with control characters, with invalid UTF-8 or with a possibly truncated URI are not tracked | task0001 AC-6 | VERIFICATION.md TS-10 |
| Denial of service | Many or long links grow the daemon's memory, or make the dump exceed the frame limit so that the snapshot is not sent (NFR1) | TM-2 | Limits on link length and dump size, removal of unused links, plain dump over the limit | task0001 AC-6 | VERIFICATION.md TS-10 |
| Denial of service | Output that makes the tracker panic stops the pane's reader or resets its screen (NFR2) | TM-3 | A separate panic guard for the tracker; the main parser keeps its state; the log has no URI | task0001 AC-5 | VERIFICATION.md TS-9 |
