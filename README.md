# eMterm

A native terminal emulator for Linux and Windows. Uses winit + wgpu + swash for the terminal window; wry (WebKitGTK / WebView2) renders the Markdown/HTML viewers and the settings panel, while the JSON/YAML viewer and the image viewer are additional native winit + wgpu windows.

## Features

- **Core Terminal**
  - Full ANSI/VT100/VT220/xterm control sequence support
  - Multi-tab terminal with independent PTY sessions, each with its own independent terminal grid size
  - Device-query responses (DA1/DA2/DSR/XTWINOPS) are delivered to the application that issued them (e.g. `tmux`) rather than rendered as visible text
  - New tab with global shell settings (`Ctrl+Shift+G`), bypassing the profile selector
  - New-tab chooser lists live tmux sessions as rows (Linux/Unix); confirming a row opens a new tab attached to that session
  - New-tab chooser shows the keyboard shortcut next to the Global Settings row and the default profile row
  - `term_core` Rust crate for the parser, grid, and Unicode width
  - Unified ring buffer with full-buffer reflow on resize
  - SlimCell scrollback compression: 76% per-cell memory reduction (34B → 8B) via StyleTable/CharTable deduplication
  - wgpu render pipeline with dirty-row tracking and a winit event loop
  - Background Color Erase (BCE) support
  - Extended OSC support: color palette set and query-with-response, plus resets (OSC 4/10/11/12, 104/110/111/112), desktop notification / progress (OSC 9), mouse cursor shape (OSC 22), iTerm2 OSC 1337 File / SetUserVar
  - Synchronized output (DEC private mode 2026) with DECRPM support detection
  - Scroll-region scrollback: lines scrolled out of a non-full-screen scroll region (DECSTBM) are preserved to scrollback instead of discarded, matching Ghostty's behavior (configurable, default on)
  - COLRv1 vector emoji rendering (skrifa + tiny-skia): sharper color emoji at fractional DPI scales, ~5 MiB smaller bundled font than the previous CBDT bitmap font

- **Rich Content Display**
  - Inline Markdown rendering via custom OSC 777 extension (CommonMark, GFM, syntax highlighting, Mermaid diagrams)
  - Large document support: no file size limit, session timeout resets per chunk
  - Markdown front matter: YAML/TOML/JSON front matter is detected and stripped from the body, shown in a collapsible metadata block with an expandable tree view; parse failures are quarantined with an error notice and raw text
  - Fullscreen Markdown viewer with outline panel (table of contents), zoom, Space/Shift+Space scrolling, and keyboard navigation
  - Markdown viewer link navigation: click `.md` links to browse related files; inline images loaded lazily (works over SSH)
  - Mermaid diagram rendering in Markdown (flowcharts, sequence diagrams, etc.) with Chart/Code toggle toolbar, a fullscreen zoom/pan popup (Spread button), and a working Copy-source button
  - Inline image rendering (Kitty Graphics Protocol and SIXEL)
  - Kitty protocol compatibility: works with kitten icat, ratatui-image, treemd, and other external tools
  - Fullscreen image viewer (pixel-perfect and fit-to-window modes, pan, wheel scroll, Space/Shift+Space scrolling)
  - HTML viewer: `emterm html <file>` renders a local HTML file as-is in a child WebView window (JS executes, network access blocked, only basedir-relative local resources load, external links open in the system browser)
  - JSON/YAML viewer: `emterm json <file>` / `emterm yaml <file>` display structured data in a native fullscreen window with an outline (tree + detail pane, default) or RAW view, syntax highlighting, and a JSON pretty-print toggle
  - Viewers render within the terminal content area; tab bar remains accessible during viewing
  - CLI commands: `emterm markdown`, `emterm html`, `emterm json`, `emterm yaml`, and `emterm image` (work over SSH, CLI-only build available)
  - File download via OSC 777: streaming I/O with no file size limit, save dialog at transfer start

- **Terminal Multiplexer**
  - `emterm mux` starts a native multiplexer daemon; GUI receives raw PTY bytes (no double-parse overhead)
  - Detach (`prefix+Ctrl+D`) / reattach (`emterm mux attach`) with full screen state restoration
  - Multiple windows per session; instant window switching (all windows stream simultaneously)
  - Vertical tab sidebar (native egui) lists mux windows by number/name with an active mark; right-edge overlay by default (fades to 35% opacity when idle, brightens on hover or right after a window switch), keybind-toggled (`Ctrl+Z Ctrl+W`), or a persistent right-edge panel (always opaque, opt-in via settings); the top tab bar shows a single consolidated `mux: <window name>` tab while attached
  - Per-pane scroll position and scrollback history preserved on window switch (no detach→reattach required)
  - Window management: `prefix+Ctrl+C` (new), `prefix+Ctrl+N`/`prefix+Ctrl+P` (navigate), `prefix+Ctrl+R` (rename), `prefix+Ctrl+T` (move/reorder with `[N]` position badge)
  - tmux.conf import: prefix key, keybindings, mouse
  - Inband APC protocol: mux control messages travel over the PTY stream (SSH-transparent, no socket forwarding needed)
  - `emterm mux new-window [-n name] [-c command]`: create named windows with initial commands from CLI
  - `emterm mux send-keys [-t window]`: pipe stdin data as key input to a mux window from CLI
  - `emterm mux script`: start daemon without attaching (for scripted workspace initialization)
  - `emterm mux kill`: gracefully terminate the daemon and all PTY sessions via IPC
  - Agent status: panes report AI-agent state (idle/working/blocked/done) via OSC 777 or `emterm agent-status`; shown as emoji badges (working ⚡, idle 💤, blocked ❓/❔, done ✅/💤) on tab/window badges and as OS notifications; badges auto-clear if the shell returns to its prompt without an explicit done/clear report (e.g. after Ctrl+C)
  - Program Status Protocol (OSC 7501): agents that implement draft 0.3 are shown on the same badges and notifications without an eMterm-specific hook, including a new `error` state; the status bar template variable `{agent_status}` shows the active tab's state
  - Agent notification toggles in Settings > Agent: independent turn-end (done) and question-waiting (blocked) notification switches, plus a visible-pane switch (notify even for the focused window's active tab), all default on
  - `next-agent-window` (`prefix+Ctrl+A` by default) cycles the active mux window through only the windows with a reported agent status, skipping the rest
  - Agent-facing API: `emterm mux read` / `emterm mux send` / `emterm mux wait` let one pane read, write to, and wait on another pane's state
  - OSC title propagation: daemon updates window names from shell OSC 0/2 sequences even while GUI is detached
  - Pane exit while detached is reaped correctly; daemon auto-shutdown fires when the last session empties
  - Correct main-buffer snapshot restore: daemon screen dump omitted for main-buffer panes whose scrollback ring has not wrapped; client replays scrollback bytes directly (eliminates progress-bar corruption after `apt install` and similar commands). Once the ring has wrapped, the daemon appends its own screen dump after the scrollback replay so lines written only once (e.g. `top`'s column header) survive a tab switch, reattach, or visibility resume.
  - Resize-interleaved output replays correctly on window/tab switch: the daemon records pane-resize markers in scrollback so each replayed segment is reconstructed at the terminal dimensions it was produced at
  - Alternate-screen apps keep their OSC 8 links and input modes (mouse reporting, application cursor/keypad, bracketed paste) after a window switch, reattach, visibility resume, or daemon upgrade
  - Fast window switching (tens of milliseconds), even for panes with large accumulated scrollback
  - Switching windows or typing in other panes stays responsive even while one pane is producing very high-volume output
  - Clean reattach: device-query response sequences (DA1/DSR/XTWINOPS/DECRPM) recorded in scrollback are stripped before replay, so detach → attach never types stray query text into the shell prompt
  - No double-applied output on tab switch / reattach / visibility resume: output already contained in a snapshot is not forwarded again, and terminal queries and viewer launches inside the overlapping chunk are re-sent exactly once, so the screen and query responses match what they would have been without the overlap
  - The mux bridge remembers the last valid scrollback-capacity report and resends it after an upgrade-driven reconnect
  - `emterm mux upgrade` replaces the running daemon in place via `execve` (Unix only): every pane's shell keeps running through the update, including alt-screen apps (e.g. Claude Code); `emterm mux attach` and `emterm mux` auto-recover a stale (protocol-mismatched) daemon via hot upgrade before falling back to a full respawn; the daemon also detects a binary update automatically on attach or mux start and self-upgrades, no manual `emterm mux upgrade` required
  - Windows support: Named Pipe IPC with daemon process detachment (survives terminal closure)
  - Included in the CLI-only build: `emterm mux --daemon` runs on headless SSH hosts without GUI dependencies

- **Status Bar**
  - Configurable status bar at the bottom of the window (default OFF, enabled in settings)
  - Template variables: `{time}`, `{cwd}`, `{git_branch}`, `{cmd:name}` with per-variable refresh rates
  - Git branch color: clean (green), dirty (yellow)
  - External content injection via OSC 777 statusbar protocol (set/clear/show/hide)
  - Custom commands: user-defined executables with configurable refresh intervals

- **Input and IME**
  - High-throughput key input (direct winit `WindowEvent::KeyboardInput`, no JSON serialization)
  - Native IME via winit `WindowEvent::Ime` (X11 / Wayland / Windows)
  - Windows IME composition (including third-party IMEs such as CorvusSKK) no longer freezes the application
  - IME position auto-adjustment for TUI applications (cursor-hidden mode positions IME at bottom-left)
  - Capture-phase clipboard shortcuts (Ctrl+Shift+C/V) compatible with IME
  - Middle-click paste (configurable on Windows; fixed native behavior on Linux)
  - Linux X11/Wayland PRIMARY selection: selecting text auto-copies to PRIMARY,
    middle-click pastes from PRIMARY (falls back to CLIPBOARD when empty), and
    PRIMARY/CLIPBOARD remain independent so `Ctrl+C` content survives selections.
    On Linux the "Copy on select" / "Middle-click paste" settings are hidden
    because PRIMARY handles them natively (and their `settings.json` values
    are ignored).
  - Shift+Enter behavior setting: pass-through, Alt+Enter rewrite (default), or LF for multiline input in AI interfaces
  - Word and line selection drag: double-click (word) or triple-click (line) then drag keeps the originally clicked word/line anchored for the whole drag; a drag survives an interleaved wheel/button press or a focus loss while the mouse button is held
  - Mouse selection clears when Enter is sent to the shell or when copying, so TUI line rewrites (e.g. Claude Code) don't leave stale highlights on screen
  - Comprehensive special key mapping (Ctrl+symbols, modified arrow keys, F-keys, Shift+Tab)
  - Alternate scroll mode (DECSET 1007): mouse wheel sends arrow keys in alternate-screen apps (default ON, configurable)
  - Mouse reporting for DEC private modes 1000/1002/1003 (X10 and SGR/1006 encodings): TUI/full-screen applications (vim, tmux, htop, Claude Code) receive clicks, drags, and wheel notches; hold Shift to force eMterm's local selection, link-open, middle-click paste, or scrollback/alternate-scroll behavior instead; eMterm's own chrome (tab bar, status bar, scrollbar, mux sidebar, window edges) always keeps its local behavior

- **Navigation**
  - OSC 133 semantic prompt jump (Ctrl+Up / Ctrl+Down)
  - Incremental text search with match highlighting (Ctrl+F)
  - Command output folding (collapse/expand)
  - Scroll-stick: while scrolled back, new output does not shift the view; any key press snaps back to the live tail
  - File path Ctrl+click to open in editor (hover-only underline)
  - URL Ctrl+click to open in browser (hover-only underline)
  - Right-click context menu for terminal area, tabs, and tab bar
  - OSC 8 hyperlinks: Ctrl+hover underlines a linked cell, Ctrl+click opens it, and (unlike the regex URL detector) hyperlinks stay clickable in the alternate screen

- **Settings and Appearance**
  - Settings panel with collapsible icon-rail navigation and seven categories
  - Dark/light/system theme with five accent color presets (Purple, Blue, Green, Orange, Pink)
  - Terminal color schemes: built-in presets plus fully user-customizable palette with horizontal layout
  - ANSI bold-brightens-color behavior (bold + color 0-7 uses bright variant, configurable)
  - Font configuration (primary, CJK/secondary, separate color/monochrome emoji) with system font picker and clear button
  - Four-tier font resolution: settings path > user font directory (drop-in overrides) > system fonts > bundled fonts
  - Separate UI font setting for the settings panel
  - Settings / Markdown / JSON-YAML viewer windows launch maximized; all windows group under one dock icon (`WM_CLASS` / `app_id` = `emterm`)
  - Terminal profiles: named shell configurations with shell, args, env vars, and working directory
  - SSH connection management: auto-detect ssh command, import from ~/.ssh/config, manage connections
  - SFTP file upload: drag and drop files onto SSH tabs to upload; non-SSH tabs paste file paths (currently unavailable on Linux Wayland — see [Known Issues](#known-issues))
  - WSL distribution detection, import, and profile integration (Windows only)
  - Configurable cursor shape, scrollbar, opacity, line height, scrollback, shell, and more
  - All keyboard shortcuts configurable
  - Modal dialogs (native and WebView) share one Material Design 3 based dialog system with consistent layout, keyboard, and coloring rules

- **Notifications**
  - Activity dot indicator on inactive tabs when new output or process events occur
  - OS desktop notifications when the window is not focused (configurable)
  - Notification throttling to prevent spam during high-frequency output
  - Notification title/body text is escaped against markup before reaching a markup-capable notification server, and is not written to the log file
  - Notification dispatch runs on a dedicated background thread; a slow or hung OS notification daemon does not affect typing latency, and a full queue (capacity 8) drops further notifications rather than blocking
  - Restart toast when the running binary no longer matches the on-disk binary after a package update, e.g. `apt`/`dpkg` (Linux)
  - Windows: application icon embedded in the `.exe` shown on all windows; a shell that exits naturally (`exit`, Ctrl+D) reliably closes its tab

- **Internationalization**
  - English and Japanese UI (auto-detected from OS locale)
  - Unicode 17.0 and Emoji 17.0 character width support
  - Correct ambiguous-width (EAW=A) character rendering for TUI compatibility
  - Text presentation mode forced for non-emoji Extended_Pictographic characters

- **CLI Argument Handling**
  - `emterm --version` prints the version and exits; `emterm --help`/`-h` prints usage (both on the GUI and CLI-only build)
  - Unrecognized top-level flags print a usage error to stderr and exit with code 2 instead of being silently ignored

- **[Claude Code Plugin](plugins/emterm/README.md)**
  - Installable Claude Code plugin (Linux) that reports Claude Code's lifecycle (working/blocked/done) to eMterm's agent-status mechanism via a hook
  - Exposes eMterm's display commands (`display-markdown`, `display-json`, `display-yaml`, `display-image`) and mux commands (`mux-read`, `mux-send`, `mux-wait`) as Claude Code skills
  - Install steps and hook reference: [plugins/emterm/README.md](plugins/emterm/README.md)

## Requirements

- [Rust](https://rustup.rs/) 1.85+
- [Bun](https://bun.sh/) 1.0+ (builds the child WebView TypeScript bundles)

### Linux (Ubuntu/Debian)

```bash
sudo apt update
sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libglib2.0-dev \
                 libasound2-dev librsvg2-dev librsvg2-bin build-essential dpkg
```

`libwebkit2gtk-4.1-dev` / `libgtk-3-dev` are required by the child WebView windows (Markdown viewer, settings panel, data viewer) via wry. `libasound2-dev` is needed for the bell sound. `librsvg2-bin` provides `rsvg-convert` for icon generation.

### Windows

Install [Microsoft Visual Studio C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/). Windows 10/11 already ships with the WebView2 runtime that the child WebView windows use.

## Installation

```bash
# Clone the repository
git clone https://github.com/m-m-n/emterm.git
cd emterm

# Install JS deps + Rust toolchains for cross-build
bun install
make setup   # downloads bundled fonts + rustup target add x86_64-pc-windows-msvc + cargo install cargo-xwin
```

### Bundled Fonts

Bundled fonts (Noto Sans CJK JP, Noto Color Emoji (COLRv1), Noto Emoji monochrome, Inconsolata, Noto Sans Symbols 2) are downloaded by `scripts/fetch-fonts.sh` and verified against pinned SHA256 hashes; they are not tracked in git. Targets that need them (`setup`, `dev`, `build`, `win-build`, `dpkg`) depend on the `fetch-fonts` target automatically.

- Re-running `make fetch-fonts` with up-to-date files is a no-op (idempotent).
- After the first successful fetch the rest of the build runs fully offline.
- The CLI-only build (`make cli-build` / `make cli-dpkg`) does not need bundled fonts and skips the fetch step.

### User Font Overrides

Drop `.ttf` or `.otf` files into the platform user font directory to override the bundled fonts without rebuilding emterm:

- Linux: `~/.local/share/net.laser5.app.emterm/fonts/` (honors `$XDG_DATA_HOME`)
- Windows: `%APPDATA%\net.laser5.app.emterm\fonts\`

The resolver consults this directory ahead of system fonts and the bundled fallback, so an override with the same family name wins automatically. Restart emterm to pick up newly-added files.

## Development

```bash
make dev   # bun run build:viewer + build:settings, then cargo run
```

## Build

```bash
make build   # Linux GUI release (src-tauri/target-host/release/emterm)
make dpkg    # build/emterm_<ver>_<arch>.deb (GUI, depends on libwebkit2gtk-4.1-0)
```

### CLI-Only Build

The CLI-only build is useful for installing on remote servers. Running `emterm markdown` / `emterm image` / `emterm json` / `emterm yaml` over SSH outputs control sequences that the local eMterm client renders as rich content — no GUI dependencies needed on the server side.

```bash
make cli-build   # cargo build --release --no-default-features
make cli-dpkg    # build/emterm-cli_<ver>_<arch>.deb (depends only on libc6)
```

The `gui` feature flag is enabled by default. With `--no-default-features` the binary drops winit / wgpu / wry / swash / etc. and ships only the CLI subcommands. A pre-built `emterm-cli` deb package is also available in [Releases](https://github.com/m-m-n/emterm/releases).

### Windows Cross-Compilation (from Linux)

Cross-compile for Windows using [cargo-xwin](https://github.com/rust-cross/cargo-xwin):

```bash
make win-build
```

This runs `cargo xwin build --release --target x86_64-pc-windows-msvc` and produces `src-tauri/target-win/x86_64-pc-windows-msvc/release/emterm.exe`. The exe is fully self-contained — no extra DLL is required because wry 0.53 embeds the WebView2 loader and the Windows 10/11 Edge runtime provides WebView2 itself.

**Prerequisites:**

```bash
# Install cargo-xwin
cargo install cargo-xwin

# Install system dependencies (Ubuntu/Debian)
sudo apt install clang lld llvm librsvg2-bin
```

- `clang`, `lld` — C/C++ cross-compiler and linker (`clang-cl`, `lld-link`)
- `llvm` — Resource compiler (`llvm-rc`)
- `librsvg2-bin` — SVG to PNG icon conversion (`rsvg-convert`)

## CLI Commands

eMterm provides helper CLI commands for outputting control sequences:

```bash
# Display Markdown in terminal
emterm markdown <file.md>

# Display image in terminal
emterm image <image.png>
```

## Known Issues

### File drag & drop does not work on Linux Wayland

On Linux, eMterm runs as a native Wayland client by default. The bundled winit version (`0.31.0-beta.2`) does not yet ship Wayland drag-and-drop support, so dropping files onto the terminal window (SFTP upload / path paste) currently does nothing on Wayland. The implementation has already landed on winit's master branch and will be picked up by updating winit once the next release is published.

Workaround: launch with the X11 backend when you need drag & drop:

```bash
EMTERM_BACKEND=x11 emterm
```

## tmux Usage Notes

### CLI Commands in tmux

Inside tmux, CLI commands (`emterm markdown`, `emterm image`) automatically wrap control sequences in DCS passthrough. Requires `allow-passthrough` enabled in tmux config:

```bash
set -g allow-passthrough on
```

### SFTP Upload Destination in tmux

When uploading files via drag & drop to an SSH tab, eMterm uses [OSC 7](https://invisible-island.net/xterm/ctlseqs/ctlseqs.html#h3-Operating-System-Commands) (working directory notification) to determine the remote upload destination. However, tmux intercepts OSC 7 from inner panes and does not forward it to the outer terminal. This causes the upload destination to default to the home directory.

To get the correct working directory in tmux, add the following to your remote shell configuration:

**bash** (`~/.bashrc`):
```bash
if [ -n "$TMUX" ]; then
  _osc7_dcs() {
    printf '\ePtmux;\e\e]7;%s\e\e\\\e\\' "$PWD"
  }
  PROMPT_COMMAND="_osc7_dcs${PROMPT_COMMAND:+;$PROMPT_COMMAND}"
fi
```

**zsh** (`~/.zshrc`):
```zsh
if [[ -n "$TMUX" ]]; then
  _osc7_dcs() {
    printf '\ePtmux;\e\e]7;%s\e\e\\\e\\' "$PWD"
  }
  precmd_functions+=(_osc7_dcs)
fi
```

This wraps OSC 7 in a DCS passthrough sequence so tmux forwards it to eMterm.

### OSC Sequences in tmux

tmux 3.4+ natively supports OSC 8 (hyperlinks), OSC 52 (clipboard), and other standard OSC sequences. To enable these features, add the `hyperlinks` terminal feature:

```bash
set -ga terminal-features ",xterm-256color:hyperlinks"
```

> **Note:** `terminal-features` is evaluated when a client connects. After changing this setting, you must detach (`Ctrl+b d`) and reattach (`tmux attach`) for it to take effect. You can verify with `tmux display -p '#{client_termfeatures}'` — it should include `hyperlinks`.

For eMterm's custom extensions (OSC 777 for Markdown/download, OSC 1337 for iTerm2 images), use `allow-passthrough` as described above. The `emterm markdown` and `emterm image` CLI commands handle DCS wrapping automatically.

#### OSC 133 Semantic Prompt in tmux

tmux 3.4+ consumes OSC 133 markers internally for its own prompt navigation (`next-prompt`/`previous-prompt`) and does not forward them to the outer terminal. This means eMterm's Ctrl+Up/Down prompt jump and command output folding do not work inside tmux by default.

To pass OSC 133 markers through to eMterm via DCS passthrough, add the following to your shell configuration. The regular OSC 133 emitted by your shell continues to work for tmux's own prompt navigation.

**bash** (`~/.bashrc`):
```bash
if [ -n "$TMUX" ]; then
  _emterm_osc133() { printf '\ePtmux;\e\e]133;%s\e\e\\\e\\' "$1"; }
  _emterm_first=1
  _emterm_precmd() {
    local ec=$?
    if [ -z "$_emterm_first" ]; then
      _emterm_osc133 "D;$ec"
    fi
    _emterm_first=
    _emterm_osc133 "A"
  }
  PROMPT_COMMAND="_emterm_precmd${PROMPT_COMMAND:+;$PROMPT_COMMAND}"
  _emterm_b=$'\ePtmux;\e\e]133;B\e\e\\\e\\'
  PS1="${PS1}\[${_emterm_b}\]"
  _emterm_c=$'\ePtmux;\e\e]133;C\e\e\\\e\\'
  PS0="${PS0}${_emterm_c}"
fi
```

**zsh** (`~/.zshrc`):
```zsh
if [[ -n "$TMUX" ]]; then
  _emterm_osc133() { printf '\ePtmux;\e\e]133;%s\e\e\\\e\\' "$1" }
  _emterm_first=1
  _emterm_precmd() {
    local ec=$?
    if [[ -z "$_emterm_first" ]]; then
      _emterm_osc133 "D;$ec"
    fi
    _emterm_first=
    _emterm_osc133 "A"
  }
  _emterm_preexec() { _emterm_osc133 "C" }
  precmd_functions+=(_emterm_precmd)
  preexec_functions+=(_emterm_preexec)
  PS1="${PS1}%{$(printf '\ePtmux;\e\e]133;B\e\e\\\\\e\\\\')%}"
fi
```

Requires `allow-passthrough on` in tmux config.

## OSC Sequence Support

eMterm supports the following OSC (Operating System Command) sequences:

| OSC | Name | Description |
|-----|------|-------------|
| 0 | SetTitleAndIcon | Set window title and icon name |
| 1 | SetIconName | Set icon name |
| 2 | SetTitle | Set window title |
| 4 | SetColorPalette | Query/set color palette entries |
| 7 | SetWorkingDirectory | Set current working directory (used for SFTP upload destination) |
| 8 | Hyperlink | Clickable hyperlinks (`Ctrl+click` to open) |
| 9 | Notification / Progress | Desktop notifications and progress indicator (ConEmu-compatible) |
| 10 | SetForegroundColor | Query/set default foreground color |
| 11 | SetBackgroundColor | Query/set default background color |
| 12 | SetCursorColor | Query/set cursor color |
| 22 | CursorShape | Push/pop cursor shape stack |
| 52 | Clipboard | Write/clear system clipboard (CLIPBOARD / PRIMARY chosen by target); read queries get no reply |
| 104 | ResetColorPalette | Reset color palette entries to defaults |
| 110 | ResetForegroundColor | Reset default foreground color |
| 111 | ResetBackgroundColor | Reset default background color |
| 112 | ResetCursorColor | Reset cursor color |
| 133 | SemanticPrompt | Prompt/command/output zone markers (used for Ctrl+Up/Down jump, output folding) |
| 777 | eMterm Extension | Inline Markdown rendering, file download, output folding, status bar control |
| 1337 | iTerm2 Protocol | Inline image display, user variables |
| 7501 | Program Status | Report agent state (idle/working/blocked/done/error/clear); shown on tab badges, notifications, and the status bar |

## Markdown Display

eMterm supports inline Markdown rendering via a custom OSC 777 extension protocol.

### Supported Features

- **CommonMark** and **GitHub Flavored Markdown (GFM)** formats
- Syntax highlighting with highlight.js (180+ languages)
- Mermaid diagram rendering (flowcharts, sequence diagrams, etc.)
- XSS protection via DOMPurify sanitization
- Theme synchronization with terminal colors (dark/light mode)
- Virtual scrolling for large documents

### Limits

| Parameter | Value |
|-----------|-------|
| Chunk size | 128 KB (Base64-encoded) |
| WASM OSC buffer limit | 16 MB per sequence |
| Session timeout | 30 seconds (reset on each chunk) |
| Maximum concurrent sessions | 10 |

### Protocol

Markdown content is transferred using OSC 777 control sequences:

```
ESC ] 777 ; emterm ; markdown ; <verb> ; <params...> ST
```

**Verbs:**
- `begin` - Start a new session (`id=<uuid>`, `format=commonmark|gfm`)
- `chunk` - Send Base64-encoded content (`id=<uuid>`, `seq=<n>`, `data=<base64>`)
- `end` - Complete and render (`id=<uuid>`)

### Usage Examples

**From command line:**
```bash
emterm markdown document.md
```

**Programmatic (works over SSH):**
```bash
#!/bin/bash
ID=$(uuidgen)
echo -ne "\e]777;emterm;markdown;begin;id=$ID;format=gfm\e\\"
echo -ne "\e]777;emterm;markdown;chunk;id=$ID;seq=0;data=$(base64 -w0 < doc.md)\e\\"
echo -ne "\e]777;emterm;markdown;end;id=$ID\e\\"
```

## Project Structure

```
emterm/
├── src-tauri/                  # The emterm Rust crate
│   ├── src/                    # Rust source (main.rs + GUI/CLI modules)
│   │   ├── main.rs             # entry: cli subcmd, --viewer, --settings, terminal
│   │   ├── lib.rs              # module roster; GUI modules behind #[cfg(feature = "gui")]
│   │   ├── cli/                # markdown / json / yaml / image subcommands
│   │   ├── settings_core.rs    # CLI-shared (Language enum + settings_path)
│   │   ├── settings.rs         # GUI-only settings runtime
│   │   └── ...                 # render/, ui/, tabs/, mux/, viewer/, window_host.rs ...
│   ├── viewer/web/             # Markdown / image / data viewer TS entry
│   ├── settings/web/           # Settings panel TS entry
│   ├── web-shared/             # TS shared between viewer & settings entries
│   ├── assets/fonts/           # Bundled Noto fonts
│   ├── build.rs                # Embeds viewer/dist + settings/dist when gui is on
│   ├── Cargo.toml              # features: default=["gui"]; --no-default-features = CLI only
│   └── tests/                  # cli_subcommands.rs (integration tests)
├── crates/
│   ├── app_settings/           # settings.json schema (serde)
│   ├── term_core/              # ANSI parser + grid + Unicode width
│   ├── term_images/            # Kitty / SIXEL decoders
│   └── mux_ipc/                # mux protocol types
├── scripts/
│   ├── build-dpkg.sh           # deb packager (GUI or EMTERM_CLI_ONLY=1)
│   ├── generate-icons.sh       # SVG → PNG icons
│   └── measure-hidden-rss.sh   # RSS sampler
├── package.json                # bun: build:viewer / build:settings / test / typecheck
└── Makefile                    # make dev / build / cli-build / win-build / dpkg / cli-dpkg
```

## Scripts

| Command | Description |
|---------|-------------|
| `bun run build:viewer` | Bundle the Markdown viewer (`src-tauri/viewer/dist`) |
| `bun run build:settings` | Bundle the settings panel (`src-tauri/settings/dist`) |
| `bun run typecheck` | Run TypeScript type checking |
| `bun test` | Run TypeScript tests |
| `make dev` | Run eMterm (debug, GUI) |
| `make build` | Release build (GUI) |
| `make cli-build` | Release build (CLI only) |
| `make win-build` | Windows cross-build via cargo-xwin |
| `make dpkg` | Build GUI deb |
| `make cli-dpkg` | Build CLI deb |

