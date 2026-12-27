# Threat Model: mux-alt-screen-input-mode-restore

## Verdict
no-applicable-threat

## Rationale
The feature adds input-mode sequences to the snapshot that the daemon sends to the client. The state behind them comes from the program running in the pane, which can be a remote program, so the pane output is a trust boundary. No STRIDE category applies to it. The added bytes are a small, fixed set of sequences that vt100 formats from its own state, so no text of the pane output reaches the snapshot through them, and their length does not grow with the input. The program can already set the same modes in the client directly while the pane is shown. The client returns every mode to its initial value before each snapshot, so one pane's modes do not reach another pane (FR6).
