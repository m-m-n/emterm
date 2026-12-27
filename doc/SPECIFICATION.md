# eMterm Specification

## Overview

eMterm is a terminal emulator for Linux and Windows. The terminal window is built with winit (event loop and IME), wgpu (GPU surface), and swash + zeno + fontdb (font rasterization). Child WebView windows (Markdown viewer, HTML viewer, settings panel) use wry (WebKitGTK on Linux, WebView2 on Windows). The JSON/YAML data viewer and the image viewer are separate native child windows built on the same winit + wgpu + egui stack as the main terminal, not WebView. The design prioritizes low-latency input performance and compatibility with AI coding tools such as Claude Code.

**Technology Stack:**
- Rust — native terminal stack: winit (event loop, IME), wgpu (GPU surface), egui (in-process UI, also used to render the JSON/YAML data viewer and image viewer child windows), swash + zeno + fontdb (font rasterization), portable-pty (PTY abstraction)
- Rust + wry — child WebView windows (Markdown viewer, HTML viewer, settings panel). Linux uses GTK + WebKitGTK, Windows uses WebView2
- TypeScript (vanilla, no framework) — child WebView frontends (`src-tauri/{viewer,settings}/web/`) and the shared web modules they import from (`src-tauri/web-shared/`)
- Bun — TypeScript bundler / test runner / package manager for the child WebView bundles only

## Architecture

```mermaid
graph TD
    User["User Input"] --> WinitEvent["winit WindowEvent::KeyboardInput"]
    WinitEvent --> App["App (Rust, main thread)"]
    App --> PTY["PTY Process (portable-pty)"]

    PTY -- "stdout bytes" --> TermCore["term_core (Rust crate)"]
    TermCore --> Render["wgpu Render Pipeline"]
    Render --> Display["GPU Surface"]

    PTY -- "OSC sequences" --> OscHandlers["OSC Handlers (Rust)"]
    OscHandlers --> MarkdownViewer["Markdown Viewer (wry)"]
    OscHandlers --> DataViewer["JSON/YAML Data Viewer (native winit+egui)"]

    App --> Settings["Settings Panel (wry)"]
```

```mermaid
graph LR
    subgraph Native["Native Process (emterm binary)"]
        App["App (winit event loop)"]
        Tabs["Tabs / PTY management"]
        TermCore["term_core crate"]
        Renderer["wgpu + swash renderer"]
        MuxDaemon["Mux Daemon"]
    end

    subgraph ChildWebViews["Child WebView Windows (wry)"]
        MarkdownViewer["Markdown Viewer"]
        SettingsPanel["Settings Panel"]
    end

    subgraph NativeChildWindows["Native Child Windows (winit + wgpu + egui)"]
        DataViewer["JSON/YAML Data Viewer"]
        ImageViewer["Image Viewer"]
    end

    App --> Tabs
    Tabs --> TermCore
    TermCore --> Renderer
    App --> MarkdownViewer
    App --> DataViewer
    App --> ImageViewer
    App --> SettingsPanel
    Tabs --> MuxDaemon
```

## Features

### Category 1: Core Terminal Engine

#### PTY Connection

Multi-session PTY management using the `portable-pty` crate. Each terminal tab is backed by an isolated PTY session.

**Key Functionality:**
- PTY sessions managed in `tabs.rs`; each `Tab` holds a `TerminalCore` and PTY pair
- PTY output is streamed from a Rust background thread, fed directly to `term_core` on the main event loop
- Session lifecycle: create on new tab, destroy on tab close or shell exit
- Configurable shell path (default: system shell from `$SHELL`)
- Configurable initial working directory

---

#### ANSI Parser and term_core

Full-featured VT100/VT220/xterm ANSI escape sequence parser implemented as a pure Rust crate (`crates/term_core`).

**Supported Sequences:**
- C0 control codes: BEL, BS, HT, LF, VT, FF, CR, SI, SO
- C1 sequences: ESC, CSI, OSC, DCS, APC, PM
- CSI sequences: cursor movement (CUU/CUD/CUF/CUB/CUP/HVP), erase (ED/EL), insert/delete (ICH/DCH/IL/DL), scroll (SU/SD), SGR attributes, DECSTBM, DECSET/DECRST (private modes)
- OSC sequences: OSC 0/2 (window title), OSC 8 (hyperlinks), OSC 52 (clipboard), OSC 133 (semantic prompts), OSC 777 (eMterm extensions), OSC 7501 (program status)
- DCS: SIXEL graphics data stream
- APC: Kitty Graphics Protocol
- SGR: 16-color, 256-color, 24-bit RGB, bold, italic, underline (single/double/curly/dashed/dotted), blink, reverse, invisible, strikethrough
- Mouse reporting: X10, normal, button-event, any-event tracking; SGR extended coordinates
- Bracketed paste mode (DECSET 2004)
- Application cursor keys (DECCKM), alternate screen (DECSET 47/1047/1049)
- Device attributes: DA1 (`CSI c`) and DA2 (`CSI > c`) report a VT500 conformance level, reflecting implemented capabilities (132-column mode, Sixel graphics, ANSI color)
- Device-query responses (DA1/DA2/DSR/XTWINOPS) are delivered back to the application that issued the query rather than rendered as visible text, including at `tmux` startup and during tab-switch-triggered resizes
- Wide (double-width) character pairs keep the grid's width invariant: overwriting, erasing, or inserting/deleting on just one half of a pair blanks the surviving half to a single-width space, across the print, erase (EL/ED), and edit (ICH/DCH/ECH) paths

**Handler Architecture:**
- `TerminalStateAccessor` trait provides a clean interface for handler access
- Handlers organized in `handlers/` directory: `print_handler`, `c0_handlers`, `csi_handlers`, `esc_handlers`
- Each handler is a pure function taking `&mut dyn TerminalStateAccessor` and sequence parameters

---

#### wgpu Render Pipeline

The terminal viewport is rendered via a wgpu GPU surface driven by the winit event loop.

**Key Functionality:**
- Honest dirty-row tracking: a frame with zero dirty rows is skipped entirely (no draw call); a per-row `CellInstance` cache and a persistent, on-demand-grown GPU instance buffer avoid full-grid reshaping and per-frame buffer allocation on frames that do have dirty rows
- Wait-driven winit event loop (`ControlFlow::Wait`) with explicit wakeups on PTY output, user input, IME events, and the cursor blink timer, instead of an always-rearmed fixed-interval poll
- Block cursor is drawn as an egui overlay pass (cell-rect fill plus an inverted glyph) rather than baked into grid instances, so cursor movement and blink do not mark unrelated rows dirty
- swash + zeno + fontdb for font rasterization and glyph atlas management
- Supports: bold, italic, underline styles, strikethrough, cursor shapes (block/underline/bar)
- Wide character support (CJK, emoji)
- Selection highlight rendering
- Configurable font family (primary, CJK/secondary, emoji), font size, line height
- Bundled fonts: Noto Sans CJK JP, Noto Color Emoji (COLRv1), Noto Emoji (monochrome), Inconsolata, Noto Sans Symbols 2 (covers prompt arrows, media control glyphs, and braille spinners used in chrome surfaces)

---

#### COLRv1 Vector Emoji Rendering

Color emoji glyphs are rasterized via a vector-direct COLRv1 paint-graph path (`skrifa` + `tiny-skia`) instead of the previous CBDT bitmap-strike path, eliminating bitmap-downscale blur at fractional DPI scales.

**Key Functionality:**
- Bundled color emoji font is `Noto-COLRv1.ttf` (COLRv1 + glyf), replacing the previous `NotoColorEmoji.ttf` (CBDT bitmap)
- Fonts with a COLR table version 1 are routed through the new `colrv1_painter` module; other fonts (CJK, Latin, Symbols, monochrome emoji) continue through the existing swash path unchanged
- Rasterized emoji are sized to the base text font's cell height (ascent + descent) with 1px padding and bbox-aware uniform scaling, so glyphs align with surrounding text
- Glyphs the COLRv1 path cannot resolve fall back to the monochrome `NotoEmoji-Regular` font via the existing fallback chain
- Reduces bundled font size by approximately 5 MiB relative to the CBDT bitmap font

---

#### Unified Buffer

Terminal display memory splits the live viewport from scrollback history: the viewport is a fixed-size ring that rotates in place, and scrollback is a separate compressed deque (see [SlimCell Scrollback Compression](#slimcell-scrollback-compression)).

**Key Functionality:**
- Viewport: `Vec<Cell>` of length `rows × cols`, rotated via a ring head so scrolling never copies cells
- Scrollback: `VecDeque<Vec<SlimCell>>`, oldest at the front; a row is compressed exactly when it crosses the viewport→scrollback boundary
- Same-width resize (row-count change only): touches only the rows that cross the viewport/scrollback boundary as a result of the height change; rows that stay on the same side are moved or left untouched
- Cross-width resize (column-count change): full reflow — decompresses affected rows, joins wrapped physical lines into logical lines, re-splits at the new column width, and tracks cursor position through the join/split
- Alternate screen buffer: no reflow on resize (lines resized in place)
- O(1) line access via index arithmetic; O(1) scroll-up (ring head advances, no array shift)

---

#### SlimCell Scrollback Compression

Per-cell memory footprint in the scrollback region is reduced by storing evicted cells as `SlimCell` (8 bytes) instead of the full `Cell` struct (34 bytes). The active viewport continues to use `Cell` for maximum render performance; only cells that slide off the viewport into scrollback are compressed.

**Key Functionality:**
- `SlimCell` struct: 8 bytes (`char_ref: u32`, `width: u8`, `flags: u8`, `style_id: u16`)
- `StyleTable`: interns cell styles (fg, bg, SGR flags, underline, hyperlink) by id; refcount GC frees unused entries
- `CharTable`: interns non-ASCII grapheme strings (ZWJ emoji, wide sequences) by id; refcount GC frees unused entries
- ASCII cells use inline encoding (`char_ref` holds up to 4-byte UTF-8 directly), bypassing `CharTable`
- Compression occurs when a viewport row is evicted to scrollback; decompression occurs on-demand for rendering, selection, and copy
- Reflow decompresses scrollback rows, runs existing reflow logic, then re-compresses

**Memory Impact:**
- Per-cell scrollback footprint: 34 bytes → 8 bytes (76% reduction)
- Total scrollback memory for a fully populated 10,000-line × 200-column grid: ≥ 50% reduction (including table overhead)

---

#### Background Color Erase (BCE)

When erase operations create blank cells, those cells inherit the cursor's current SGR background color instead of always using the default background.

**Key Functionality:**
- Applies to: EL (Erase in Line), ED (Erase in Display), ECH (Erase Character), ICH/DCH (Insert/Delete Character), scroll operations, IL/DL (Insert/Delete Line)
- BCE is always enabled (no DECBKM mode toggle)
- Ensures applications that set a custom background color before erasing display correctly

---

#### DECTCEM Cursor Visibility Sync

Cursor visibility toggles correctly in response to DECTCEM escape sequences from TUI applications.

**Key Functionality:**
- CSI ?25l hides the cursor
- CSI ?25h shows the cursor

---

#### Extended OSC Escape Sequence Support

Terminal color query/set, desktop notification, and iTerm2-compatible OSC sequences are handled beyond OSC 0/1/2/7/8/52/133/777.

**Key Functionality:**
- OSC 4/10/11/12 — color palette / default foreground / background / cursor color set and query; a query (`?` payload) receives a `rgb:rrrr/gggg/bbbb` response over the same device-response channel as DA1/DSR, terminated to match the query (BEL or ST); malformed queries produce no response and no theme change
- Unset OSC 4 palette indices 16-255 report the standard xterm color-cube / grayscale-ramp value until explicitly set
- OSC 104/110/111/112 — color resets restore the active color scheme's value rather than a stale fallback, so a query issued after a reset reports the same color the renderer is using
- OSC 9 — desktop notification / progress bar
- OSC 22 — mouse cursor shape
- OSC 1337;File and OSC 1337;SetUserVar — iTerm2 inline image and user-variable protocol

---

#### Synchronized Output (DEC Private Mode 2026)

Support for DEC Private Mode 2026, which lets terminal applications signal batched screen updates to avoid flicker.

**Key Functionality:**
- Mode 2026 set/reset (`CSI ?2026h` / `CSI ?2026l`) tracked in `term_core`
- `CSI ?2026$p` (DECRPM) reports whether the mode is set or reset, so applications can detect support
- Mode is implicitly reset when switching to/from the alternate screen buffer (modes 47/1047/1049)

---

#### Scroll Region Scrollback

Lines scrolled out of a DEC scrolling region (DECSTBM) are transcribed to scrollback instead of discarded, matching Ghostty 1.3.0's behavior, so TUIs that redraw within a scroll region (e.g. Codex TUI) leave a readable scrollback history.

**Key Functionality:**
- Transcription applies only when the region's top margin is the screen's first row, there is no left/right margin, the alternate screen is inactive, and scrollback capacity is non-zero
- If any of those conditions does not hold, output is byte-for-byte identical to the pre-existing in-place scroll behavior
- Full-screen scrolling, the alternate screen (e.g. Claude Code), vim, and less are unaffected
- Configurable via `scroll_region_scrollback_enabled` in settings (default on); takes effect immediately on existing tabs when changed

---

### Category 2: Rich Content Display

#### Markdown Rendering

Inline Markdown rendering via a custom OSC 777 extension protocol. Content is displayed in a child wry WebView window.

**Key Functionality:**
- CommonMark and GitHub Flavored Markdown (GFM) format support
- Syntax highlighting via highlight.js (180+ languages)
- Mermaid diagram rendering (flowcharts, sequence diagrams, Gantt, etc.)
- XSS protection via DOMPurify sanitization
- Theme synchronization (dark/light mode follows terminal theme)
- Virtual scrolling for large documents
- Session-based transfer: `begin` / `chunk` / `end` verbs via OSC 777
- No artificial size limit: arbitrarily large documents are supported
- Session timeout resets on each chunk receipt to support slow or large transfers

**Protocol:**
```
ESC ] 777 ; emterm ; markdown ; <verb> ; <params...> ST
```
- `begin`: Start session (`id=<uuid>`, `format=commonmark|gfm`)
- `chunk`: Send Base64-encoded content (`id=<uuid>`, `seq=<n>`, `data=<base64>`)
- `end`: Complete and render (`id=<uuid>`)

**Transfer Parameters:**
| Parameter | Value |
|-----------|-------|
| Chunk size | 128 KB (Base64-encoded) |
| Session timeout | 30 seconds (reset on each chunk) |
| Maximum concurrent sessions | 10 |

---

#### Markdown Fullscreen Viewer

A fullscreen overlay viewer for rendered Markdown content, rendering within the terminal content area so the tab bar remains accessible.

**Key Functionality:**
- Opens over the terminal content area (tab bar stays visible)
- Keyboard navigation: arrow keys, Page Up/Down, Home/End, Space/Shift+Space for scrolling
- Zoom control: Ctrl+= / Ctrl+- / Ctrl+0 to adjust font size (font-size based, not transform scale)
- ESC or click outside to close
- Smooth scroll animation
- Outline (table of contents) panel on the left when viewport width is 1200px or wider
- Outline lists h1-h3 headings in a tree structure with indentation; clicking a heading scrolls to it
- Currently visible heading is highlighted in the outline (IntersectionObserver-based)
- Outline panel is hidden when no h1-h3 headings exist in the document

**Keyboard Shortcuts:**
| Key | Action |
|-----|--------|
| `Escape` | Close viewer |
| `Arrow Up / Down` | Scroll |
| `Page Up / Down` | Scroll by page |
| `Space` | Scroll down ~85% of viewport |
| `Shift+Space` | Scroll up ~85% of viewport |
| `Home / End` | Jump to top/bottom |
| `Ctrl+=` / `Ctrl+-` | Zoom in/out |
| `Ctrl+0` | Reset zoom |

---

#### Mermaid Diagram Rendering

Mermaid code blocks in Markdown documents render as SVG diagrams with an interactive toolbar.

**Key Functionality:**
- Detects `mermaid` fenced code blocks and renders them as SVG using mermaid.js
- All Mermaid diagram types are supported (flowchart, sequence, Gantt, class, etc.)
- Dark theme applied via `themeVariables` for correct colors in the dark viewer
- On syntax error, the original source is shown as a regular code block
- mermaid.js is loaded only when mermaid blocks are present (lazy loading)
- Security: mermaid.js `securityLevel` set to `strict`; user-authored SVG in Markdown remains blocked by DOMPurify
- Chart/Code/Spread/Copy toolbar: switch between rendered SVG diagram and original source code view, open a zoom popup, or copy the Mermaid source
- Copy button copies the Mermaid source code to clipboard (available in both diagram and code views)

**Zoom Popup:**
- The Spread button opens a fullscreen overlay with a clone of the diagram, fit to the window (minus 10% padding) at `scale = 1.0`
- Zoom: `+`/`-` buttons and keyboard step by 0.25 (additive); mouse wheel zooms by a factor of 1.1 per notch; clamped to `[0.25, 5.0]`
- Pan: left-mouse drag; arrow keys pan 40px per press
- Reset: `0` key or reset button restores `scale = 1.0` and centered pan
- Close: `×` button, click on the overlay background, or `Escape` (a single `Escape` press closes only the popup, not the Markdown viewer window)
- Tab / Shift+Tab cycles focus within the popup's four buttons (close, zoom-in, reset, zoom-out)
- Background page scroll is locked while the popup is open

**Keyboard Shortcuts (Zoom Popup):**
| Key | Action |
|-----|--------|
| `Escape` | Close popup |
| `+` / `-` | Zoom in/out by 0.25 |
| `0` | Reset zoom and pan |
| `Arrow keys` | Pan |
| `Tab` / `Shift+Tab` | Cycle focus within popup buttons |

---

#### Markdown Color Themes

Multiple color palettes for the Markdown viewer.

**Palettes:**
- Dark themes: Default Dark, Solarized Dark, GitHub Dark, Dracula, Pink Dark
- Light themes: Default Light, Solarized Light, GitHub Light, One Light, Pink Light
- Configurable in Settings under Markdown Viewer

---

#### Markdown Viewer Font Settings

Configurable fonts for the Markdown viewer, independent of terminal fonts.

**Settings:**
- Body font family (system font picker)
- Code block font family (system font picker)
- Base font size (pt)

---

#### Markdown Front Matter

Detects YAML / TOML / JSON front matter at the very start of a Markdown document, strips it from the body before rendering, and presents it in a collapsible metadata block.

**Key Functionality:**
- Detects YAML (`---`), TOML (`+++`), and bare JSON (`{...}`) front matter at the start of the document; a UTF-8 BOM before the delimiter is tolerated
- Strips the extracted block (including delimiters) from the source passed to the Markdown renderer, so delimiters are never mis-rendered as a horizontal rule or setext heading
- Collapsed-by-default block above the rendered body, showing a "Front Matter" label and a format badge (YAML/TOML/JSON); clicking the header toggles expansion
- Expanded view shows an always-fully-expanded tree of the parsed data (one row per key at every nesting level, array elements keyed as `[i]`)
- Tree building is capped by a recursion depth of 128 and a node budget of 2000; past either cap the tree is truncated with a notice
- Parse failures are quarantined: the block is still stripped from the body, the header shows a parse-error indication, and the raw front matter text (escaped) is shown when expanded
- Documents without front matter render byte-identically to before (no block, no source change)

---

#### Image Display

Inline image rendering supporting two standard protocols.

**Supported Protocols:**
- **Kitty Graphics Protocol** (APC `G` command): PNG, JPEG, GIF via base64-encoded APC sequences; supports `image_id` for image management and correlated display
- **SIXEL** (DCS): Color palette-based pixel graphics via DCS data stream

**Key Functionality:**
- Images rendered in-place within the terminal text flow
- Kitty `image_id` used to correlate upload and display commands
- SIXEL palette: up to 256 colors per image
- Images stored in memory for the session duration
- Images scroll with terminal content

**Kitty Protocol Compatibility:**
- Kitty query responses (`a=q`) are synchronous, delivered in the same PTY data processing pass
- XTWINOPS device responses: CSI 14t (text area pixel size), CSI 16t (cell size), CSI 18t (text area in characters)
- External tools using ratatui-image, crossterm capability detection, and kitten icat work correctly
- Animation frame commands (`a=f`, `a=a`) are handled by the image pipeline

---

#### Image Fullscreen Viewer

A fullscreen overlay for viewing terminal images at full resolution, rendering within the terminal content area so the tab bar remains accessible.

**Key Functionality:**
- Two display modes: **Pixel Perfect** (1:1 pixel mapping) and **Fit to Window** (scaled to viewport)
- Toggle between modes with `f` key
- Pan support: mouse drag and mouse wheel scroll
- Wheel scroll: vertical pan; Shift+wheel: horizontal pan
- Pan is bounded to the image overflow area
- Close with `Escape`

**Keyboard Shortcuts:**
| Key | Action |
|-----|--------|
| `f` | Toggle Pixel/Fit mode |
| `Escape` | Close viewer |
| `Space` | Scroll down ~85% of viewport |
| `Shift+Space` | Scroll up ~85% of viewport |

---

#### JSON/YAML Viewer

`emterm json PATH` / `emterm yaml PATH` display a structured data file in a native fullscreen child window (winit + wgpu + egui), separate from the wry-based WebView viewers.

**Key Functionality:**
- Outline view (default): left tree pane, fully expanded, resizable (280pt initial width, 200–600pt range); right detail pane re-serializes the selected subtree in the source format with 2-space indent
- RAW view: full source text with a Copy button
- Syntax highlighting for keys, strings, numbers, booleans, and null values
- Parse errors: red banner (`Parse error: …`), plain-text RAW view only; outline view unavailable and locked
- CLI side (`emterm json` / `emterm yaml`) works in the CLI-only build; the viewer window itself requires the `gui` feature

**Keyboard Shortcuts:**
| Key | Outline View | RAW View |
|-----|--------------|----------|
| `Esc` | Close viewer | Close viewer |
| `r` | Switch to RAW | Switch to Outline |
| `p` | (no effect) | Toggle JSON pretty-print |
| `Up`/`Down`/`PageUp`/`PageDown`/`Home`/`End` | Tree navigation | Scroll |
| `Space` / `Shift+Space` | (no effect) | Page scroll (~85% viewport) |

---

#### HTML Viewer

`emterm html PATH` displays a local HTML file in a child WebView window, rendering it as-is with no eMterm styling. Intended for reviewing AI-generated HTML documents, not as a full browser.

**Key Functionality:**
- CLI validates the input (`.html`/`.htm` extension case-insensitive, regular file, ≤ 10MB), then emits an OSC 777 sequence (kind `html`) with a session UUID and the file's basedir
- GUI opens a child WebView window that renders the document directly (no Markdown renderer, no eMterm stylesheet)
- Inline and basedir-local JavaScript executes normally
- Network isolation: all remote resource loading (scripts, stylesheets, images, fonts, fetch/XHR, WebSocket) is blocked via CSP / request interception on both platforms
- Basedir-relative local resources (images/CSS/JS) resolve against the file's directory; resolution outside the basedir subtree is denied
- `http(s)` links open in the system default browser; the WebView never navigates away from the loaded document; in-page anchors (`#fragment`) work
- Works in the CLI-only build (`--no-default-features`)
- Mux snapshot replay strips the launch sequence and does not relaunch the viewer

**Protocol:**
```
ESC ] 777 ; emterm ; html ; <verb> ; <params...> ST
```
Uses the same `begin` / `chunk` / `end` session transfer pipeline as the Markdown viewer (128 KB Base64-encoded chunks).

---

#### CLI Display Commands

Helper CLI subcommands to output OSC control sequences for Markdown, HTML, JSON/YAML, and image display.

**Commands:**
```bash
emterm markdown <file.md>    # Output OSC 777 sequences to display Markdown
emterm html <file.html>      # Output OSC 777 sequences to display an HTML file
emterm image <image>         # Output APC/DCS sequences to display image
emterm json <file>           # Output sequences to display JSON data
emterm yaml <file>           # Output sequences to display YAML data
```

These commands work over SSH because they write control sequences to stdout, which the terminal emulator receives and processes. Inside tmux, sequences are automatically wrapped in DCS passthrough.

---

#### Markdown Viewer Navigation

The `emterm markdown` CLI enters an interactive mode (when stdin is a TTY) to serve on-demand requests for linked files and images, enabling full navigation over SSH.

**Key Functionality:**
- Clicking `.md` links in the viewer navigates to the linked Markdown file (relative or absolute paths)
- Inline images referenced by local paths are loaded lazily (IntersectionObserver-based)
- CLI interactive loop: handles `navigate PATH`, `image REQ_ID PATH`, and `quit` commands via PTY
- Pipe mode (stdin not TTY): one-shot exit, backward compatible
- `basedir` parameter added to OSC 777 markdown `begin` sequence for path resolution
- External `http`/`https` links continue to open in the system browser
- CLI exits on `quit` command or stdin EOF (SSH disconnect)

---

#### Download Streaming

File download via the OSC 777 download protocol uses streaming I/O, eliminating the memory requirement to hold the entire file at once.

**Architecture:**
- CLI sender: reads file in 8MiB chunks, base64-encodes each chunk individually, outputs OSC chunk immediately
- Backend: maintains a handle registry (max 10 concurrent, 120s idle timeout); decodes and writes each chunk to disk without buffering

**Key Functionality:**
- No file size limit
- Save dialog appears at transfer start (`begin` event), not at completion
- Error recovery: on write failure, partial file is deleted and frontend is notified
- OSC sequence format: `begin` / `chunk` / `end` verbs

---

### Category 3: Multi-Tab Management

#### Tab Bar

A horizontal tab bar for managing multiple terminal sessions.

**Key Functionality:**
- Create new tabs (Ctrl+Shift+T or new tab button)
- Close tabs (Ctrl+Shift+W or close button)
- Switch tabs (Ctrl+Tab / Ctrl+Shift+Tab, or click)
- Drag-and-drop tab reordering with scroll and active-tab indicator
- Each tab has an independent PTY session and terminal state
- Tab titles updated dynamically via OSC 0/2

---

#### Per-Tab Independent Grid Size

Each tab holds its own PTY/core grid size independently, instead of a single app-wide grid size being force-distributed to every tab.

**Key Functionality:**
- Switching tabs, attaching/detaching mux, or toggling cell-area-affecting UI (sidebar persistent mode) resizes only the visible tab's PTY, not other tabs
- Prevents resize-response fragments (e.g. XTWINOPS text-area replies) from leaking into other tabs' shells, including tmux-hosted shells

---

#### Toggle Tab Bar

The tab bar visibility can be toggled to maximize terminal space.

**Key Functionality:**
- Toggle with `Ctrl+Shift+B`
- State persisted in settings

---

#### Dynamic Tab Title

Tab titles update dynamically based on OSC window title sequences from the running shell or application.

**Supported Sequences:**
- OSC 0: Set icon name and window title
- OSC 2: Set window title only

---

#### Shell Exit Behavior

Configurable behavior when the shell process exits.

**Options:**
- Close the tab when the shell exits
- Auto-close the application when the last tab closes

---

#### Activity Notifications

Notification system for terminal activity in background tabs.

**Key Functionality:**
- Dot indicator on inactive tabs with new output
- OS desktop notifications (configurable)
- Notification on bell character (BEL) or any output activity
- Click on OS notification to focus the tab
- Throttling to prevent notification spam during high-frequency output
- Notification title/body text is escaped against markup before being sent to a notification server that reports markup support, and is not written to the log file

---

#### Right-Click Context Menu

Native context menus for terminal area, tab elements, and tab bar empty space.

**Menu Areas:**
- **Terminal viewport**: Copy (if selection), Paste, Open URL (if URL at cursor), Copy URL
- **Tab**: Close tab
- **Tab bar empty space**: New tab, Open profile (if profiles defined)

**Key Functionality:**
- Menu items have dynamic enable/disable states based on current context
- OS-standard appearance
- Fully localized (English and Japanese)

---

#### New Tab with Global Settings Shortcut

A dedicated keybind opens a new tab using global shell settings directly, bypassing the profile selector or default-profile logic.

**Key Functionality:**
- Separate `new_tab_global` keybind (default `Ctrl+Shift+G`), configurable in Settings → Keybinds → Tab Management
- Existing `new_tab` behavior (`Ctrl+Shift+T`, including default-profile auto-selection) is unchanged

---

#### tmux Session Rows in the New-Tab Chooser

The new-tab chooser (opened by the tab bar's + button) lists one row per live tmux session, and confirming a row opens a new tab attached to exactly that session. Linux/Unix only.

**Key Functionality:**
- Rows are discovered by scanning live tmux sockets under `$TMUX_TMPDIR` (fallback `/tmp/tmux-{uid}/`) via a Unix-domain connect probe, then enumerating each socket's sessions with `tmux -S {socket_path} list-sessions -F #{session_name}` (bounded by a per-socket timeout of at most 300ms); stale sockets are filtered out and discovery re-runs each time the chooser opens
- Row label: `tmux: {session_name}` for the default socket, or `tmux: {socket_name}: {session_name}` for a named socket (`tmux -L`)
- Confirming a row spawns a new tab running `tmux -S {socket_path} attach-session -t ={session_name}` (the `=` prefix forces exact-name matching)
- A socket whose sessions cannot be enumerated falls back to a single row labeled `tmux: {socket_name}`, attaching via `tmux -S {socket_path} attach`
- Sessions already attached by another client are listed like any other session
- With zero live tmux sockets, the chooser is unchanged (no tmux rows shown)

**Shortcut Hints:**
- The chooser shows the resolved keyboard shortcut at the right edge of the "Global Settings" row (`keybinds.new_tab_global`, default `Ctrl+Shift+G`) and of the default profile's row (`keybinds.new_tab`, default `Ctrl+Shift+T`)
- Other profile rows and tmux rows show no label; the `Ctrl+Shift+P` profile selector shows no labels
- Labels follow the current keybind settings, are written in canonical form (Ctrl, Shift, Alt order, uppercase letters), and are omitted when another higher-priority action holds the same chord
- Long shell paths are truncated before the label so they never overlap

---

### Category 4: Input and IME

#### Key Input Performance

Key input is optimized for high-throughput key repeat.

**Key Functionality:**
- Direct winit `WindowEvent::KeyboardInput` handling (no JSON serialization overhead)
- Binary key input path: bytes written directly to PTY
- Reduced lock contention in the PTY write handler
- Single-key latency is not degraded

---

#### IME Input Support (Native)

Japanese and other CJK input via IME is fully supported through the native winit IME API.

**Key Functionality:**
- winit `WindowEvent::Ime` events for composition, conversion, and commit
- X11 (fcitx5, ibus) and Wayland IME support on Linux
- Windows IME support
- IME position auto-adjustment for TUI applications: when cursor is hidden (as in Claude Code), the IME candidate window is repositioned to the bottom-left of the terminal
- SKK input works correctly
- Windows IME composition (including third-party IMEs such as CorvusSKK) no longer freezes the application; the Windows IME-cursor-position path calls IMM32 directly instead of routing through winit

---

#### IME Clipboard Shortcuts

`Ctrl+Shift+C` (copy) and `Ctrl+Shift+V` (paste) work correctly even when IME is active.

**Key Functionality:**
- Clipboard copy: copies current terminal selection to system clipboard
- Clipboard paste: reads system clipboard and writes to PTY
- Large paste content is chunked to avoid buffer overflow

---

#### Special Key Handling

Comprehensive terminal key sequence mapping for all standard terminal keys.

**Key Functionality:**
- Ctrl+symbol control characters: `Ctrl+[`, `Ctrl+]`, `Ctrl+\`, `Ctrl+Space`, etc.
- xterm-style modifier parameter sequences for modified special keys (Ctrl/Shift/Alt + Arrow/Home/End/F-keys)
- Shift+Tab sends CSI Z (back-tab sequence)
- Ctrl+J blocking configurable via settings

---

#### Word and Line Selection Drag

Double-click selects a word and triple-click selects a line; continuing to hold and drag extends the selection while keeping the originally clicked word or line anchored (pivot) for the whole drag.

**Key Functionality:**
- Double-click selects the word under the cursor; dragging extends the selection word-by-word, with the origin word remaining part of the selection regardless of drag direction
- Triple-click selects the line under the cursor; dragging extends the selection by full rows, with the origin line remaining part of the selection regardless of drag direction
- Dragging back into the origin word/line collapses the selection to exactly that word/line
- Selection updates in real time during drag; word/line boundaries are recomputed against the live buffer on each extend
- Selection endpoints stay correct while scrolling, including when scrollback rows are evicted during the drag
- The selection (and its pending drag anchor) clears when Enter is forwarded to the PTY (any `shift_enter_behavior` mode) or when copying via `keybinds.copy`, so highlights stranded by TUI line rewrites (e.g. Claude Code) don't linger
- IME composition-commit Enter, modifier-only key presses, and other PTY-forwarded keys (printable keys, cursor keys, etc.) do not clear the selection, so a selection survives while the user keeps reading and typing
- A left-button drag survives an interleaved wheel notch, a second button press, or the window losing focus while the button is still held; it terminates on the next left-button release

---

#### Mouse Reporting (DEC Private Modes)

Terminal applications that enable DEC private mouse-tracking modes 1000 (normal / click tracking), 1002 (button-event / drag tracking), or 1003 (any-event tracking) receive pointer events on the terminal grid instead of eMterm's local pointer handling.

**Key Functionality:**
- Encodings: X10 (`CSI M Cb Cx Cy`) by default, or SGR extended coordinates (DECSET 1006, `CSI < Cb ; Cx ; Cy M` / `m`) when the application requests it
- Reported events: button press/release, motion (gated by the active mode: 1000 none, 1002 only while a button is held, 1003 always), and wheel notches (button codes 64/65) on both the main and alternate screen
- Reports carry the Ctrl and Alt/Meta modifier bits and are written to the active tab's PTY, including a mux-attached remote pane
- Shift is the sole local override: holding Shift always uses eMterm's local behavior (text selection, Ctrl+click link open, middle-click paste, scrollback/alternate-scroll wheel) instead of reporting, even while a tracking mode is active
- eMterm's own chrome (tab bar, status bar, scrollbar overlay, mux sidebar, CSD title bar and edge-resize zones, profile selector) is never reported and keeps its local behavior regardless of tracking mode
- In the X10 encoding, a column or row beyond 223 produces no report (coordinates are never clamped); the SGR encoding has no such limit
- Sub-notch (trackpad / pixel-delta) wheel input accumulates across events until a whole notch is available, so high-precision scrolling is not silently dropped on the report path
- Wheel-notch duplication per event is capped at `MAX_WHEEL_REPORT_NOTCHES` (100), bounding worst-case PTY writes from inertial or synthetic wheel bursts

---

#### Middle-Click Paste

Middle mouse button (wheel click) pastes clipboard contents into the terminal.

**Key Functionality:**
- On Windows, middle-click reads from the system CLIPBOARD. The `middle_click_paste` boolean setting (default: `true`) controls this.
- On Linux, middle-click reads from the X11/Wayland PRIMARY selection first and falls back to CLIPBOARD when PRIMARY is empty. The `middle_click_paste` setting in `settings.json` is ignored on Linux.
- Single-line text is pasted immediately; multi-line text shows a confirmation dialog
- While a mouse-tracking mode is active, middle-click is reported to the application instead of pasting, unless Shift is held (see Mouse Reporting)

---

#### Linux PRIMARY Selection

Linux (X11 and Wayland) has two independent clipboards that eMterm honors:
- **CLIPBOARD** — populated by `Ctrl+C`, read by `Ctrl+V`
- **PRIMARY** — populated automatically on text selection, read by middle-click

**Behavior:**
- Selecting text in the terminal automatically writes to PRIMARY
- Middle-click pastes from PRIMARY (falling back to CLIPBOARD when empty)
- `Ctrl+C` / `Ctrl+Shift+C` operate on CLIPBOARD only
- OSC 52 writes and clears are applied to the system clipboard on every pump, selected by the target: `c` selects CLIPBOARD, `p` selects PRIMARY, `cp` / `pc` select both; an empty target or one made only of `s`, `0`-`7`, `q` selects CLIPBOARD. On Windows every target writes to CLIPBOARD
- An OSC 52 write with an empty payload clears the selected selection; OSC 52 read queries are drained and discarded without a reply
- OSC 52 content replayed from a mux snapshot never writes to or clears the system clipboard
- On Linux the "Copy on select" and "Middle-click paste" toggles are hidden from the settings UI

---

#### Shift+Enter Behavior

`shift_enter_behavior` setting selects what byte sequence a bare Shift+Enter (no Ctrl/Alt) sends to the PTY.

**Key Functionality:**
- `none`: Shift+Enter sends `[0x0d]` (CR), same as plain Enter
- `alt_enter` (default): Shift+Enter sends the same escape sequence as Alt+Enter (`[0x1b, 0x0d]`)
- `lf`: Shift+Enter sends the single byte `0x0a` (LF)
- `kitty_csi_u`: Shift+Enter sends the raw bytes `\x1b[13;2u`; not offered in the settings-panel select unless it is the currently loaded value (hidden option kept for existing configurations)
- Ctrl/Alt modifier combinations (including Ctrl+Shift+Enter) are unaffected by this setting
- Legacy `shift_enter_as_alt_enter` boolean is migrated transparently: `true` → `alt_enter`, `false` → `none`
- Additional mappings: Shift+Backspace sends `[0x7f]` (DEL); Shift+Escape sends `[0x1b]`

---

#### Alternate Scroll Mode (DECSET 1007)

DEC private mode 1007 translates mouse wheel notches into arrow-key sequences sent to the PTY while the terminal is in alternate-screen mode.

**Key Functionality:**
- Default ON; each wheel notch sends three `ESC[A` (up) or `ESC[B` (down) while in alternate screen
- Shift+wheel behaves the same as plain wheel
- On the main screen the wheel still scrolls eMterm's own scrollback (no PTY bytes sent)
- `alternate_scroll_enabled` setting (Settings → Terminal, default ON) opts out
- Superseded by mouse reporting when a tracking mode is active: wheel notches are reported to the application instead, on both screens, unless Shift is held (see Mouse Reporting)

---

### Category 5: Navigation

#### Semantic Scroll and Search

OSC 133 Semantic Prompt zones enable structured navigation between command prompts.

**Key Functionality:**
- OSC 133 marks: `A` (prompt start), `B` (command start), `C` (output start), `D` (output end)
- A mark is recognized only when the first `;`-separated token of the payload is exactly `A`, `B`, `C` or `D`; malformed tokens (e.g. `133;AB`) are ignored
- Prompt jump: `Ctrl+Up` / `Ctrl+Down` to jump between prompt zones
- Text search: incremental search with match highlighting
- Search: `Ctrl+F` to open, `Enter`/`Shift+Enter` to navigate matches, `Escape` to close
- `SemanticZoneTracker` maintains zone index; adjusts on scrollback eviction

---

#### Output Folding

Command output blocks can be collapsed and expanded.

**Key Functionality:**
- Fold regions defined by OSC 133 `C`→`D` pairs (standard) or custom OSC 777 `fold` verb
- Collapsed block shows a single summary line with expand indicator
- `FoldManager` tracks fold state and visible line mapping
- Keyboard shortcut to toggle fold at cursor position
- Custom fold regions can be explicitly annotated via OSC 777

---

#### File Path Click-to-Open

File paths detected in terminal output can be opened in an editor via `Ctrl+click`.

**Key Functionality:**
- Regex-based file path detection in rendered text (supports `path:line:col` format)
- Underline appears only on hover (not always visible)
- `Ctrl+click` opens the file in the configured editor command
- Configurable editor command (e.g., `code`, `vim`, `hx`)
- Supports absolute and relative paths; relative paths resolved against shell CWD (via OSC 7), with `canonicalize()` applied so symlinks resolve correctly

---

#### URL Click-to-Open

URLs detected in terminal output open in the system browser via `Ctrl+click`.

**Key Functionality:**
- URL detection via regex pattern matching
- Underline appears only on hover (not always visible)
- Each character's actual foreground color is used for the underline
- `Ctrl+click` opens URL in default browser
- OSC 8 hyperlink sequences are also supported (explicit hyperlink markup): a cell with a non-zero hyperlink id underlines and switches to a hand cursor on Ctrl+hover, and — unlike the regex-based URL detector, which stays disabled in the alternate screen — OSC 8 hyperlinks remain clickable inside the alternate screen

---

#### Scroll-Stick and Auto-Resume

While scrolled back into scrollback history, the visible content stays anchored to the same point as new PTY output arrives, instead of drifting. Pressing any key that would be sent to the PTY automatically returns the view to the live tail.

**Key Functionality:**
- Scroll position advances by the same delta as new scrollback growth, keeping the anchored view visually fixed
- When scrollback capacity is exceeded, the view clamps at the top of the available scrollback and older lines flow off the top
- Follow-the-tail behavior preserved when scrolled to the bottom
- Any key input that writes bytes to the PTY snaps the view back to the live tail; bare modifiers (Shift / Ctrl / Alt alone) do not
- Alt-screen and partial DECSTBM scroll regions unaffected

---

### Category 6: Settings and Appearance

#### Settings Panel

A full settings panel rendered in a child wry WebView window.

**Categories:**
1. **UI Settings** - Theme, color presets, UI font, tab bar, window behavior
2. **Keybinds** - All configurable keyboard shortcuts
3. **Terminal Appearance** - Font, colors, cursor, scrollbar, padding, opacity, line height
4. **Terminal Behavior** - Shell, scrollback, scroll speed, bell, URL detection, copy-on-select, middle-click paste, Shift+Enter behavior
5. **Notifications** - Desktop notifications and tab activity indicators
6. **Markdown Viewer** - Body font, code font, font size, color theme
7. **Profiles** - Named shell configurations for tab creation

**Key Functionality:**
- Collapsible navigation: hamburger toggle shrinks nav column to an 80px icon-only rail
- SVG icons on each category navigation item
- Description texts for each setting item
- All settings persisted to JSON configuration file
- Live preview for most appearance settings
- Validation with localized error messages

---

#### UI Theme

Dark/light/system theme toggle with color accent presets.

**Key Functionality:**
- Theme modes: Dark, Light, System (follows OS preference)
- Accent color presets: Purple, Blue, Green, Orange, Pink (Sakura)
- Each preset has dark and light variants
- Theme applied via CSS custom properties

---

#### Terminal Color Schemes

Terminal foreground/background/ANSI palette colors are configurable.

**Built-in Presets:**
- eMterm (default)
- Solarized Dark / Solarized Light
- Monokai
- Dracula
- Nord

**User-Customizable:**
- Inline color editor in the Settings panel
- Edit all 16 ANSI colors plus foreground, background, cursor
- Color picker with hex input
- Horizontal palette layout (special colors row, ANSI 0-7 row, ANSI 8-15 row)
- Custom schemes saved alongside preset selection

**ANSI Color Resolution:**
- Bold attribute + standard foreground color (0-7) automatically uses the bright variant (8-15)
- Bold-brightens behavior is configurable (default: ON)

---

#### Font Settings

Three-field font configuration to handle multi-script text correctly.

**Fields:**
- **Primary font**: Latin characters and general use
- **Secondary font**: CJK and other fallback scripts
- **Emoji font**: Emoji rendering

**Font Picker:**
- System font enumeration
- Search and preview in the picker UI
- Fonts categorized by type (monospace, sans-serif, etc.)
- Clear button to reset to default generic font family

---

#### UI Font

A separate font family setting for the application UI (settings panel and other UI elements).

**Key Functionality:**
- Configurable in UI Settings category
- Independent from terminal fonts

---

#### Unicode and Emoji Rendering

**Ambiguous Width Characters (EAW=A):**
- All EAW=A characters occupy exactly 1 grid cell (matching `wcwidth()` behavior of TUI apps)
- Glyph rendering shrinks oversized glyphs to fit within a single cell

**Emoji Text Presentation:**
- Extended_Pictographic characters with `Emoji_Presentation=No` and no variation selector are forced to render in text presentation (monochrome)
- Prevents unintended color emoji rendering for symbols like `✳ ☀ © ® ™`

**Combining and Zero-Width Character Composition:**
- A standalone-arriving zero-width character (variation selector or combining mark) retroactively merges into the most recently written cell instead of overwriting the cell at the cursor
- Keycap clusters (e.g. `5️⃣` = digit + VS16 + U+20E3) compose into a single width-2 cell; the same digit without VS16 composes into a width-1 cell
- Combining accents that arrive as a separate write (e.g. `e` followed by U+0301) merge into the preceding character instead of corrupting it
- A zero-width character with no preceding base cell (e.g. start of line) is dropped rather than written
- VS16 is stripped from the codepoint sequence before emoji font shaping so keycap ligatures match, while font/presentation selection still uses the full cluster

**Unicode and Emoji version support:**
- Unicode 17.0 and Emoji 17.0 character width tables

---

#### Additional Appearance Settings

**Cursor:**
- Shapes: Block, Underline, Bar
- Blink enable/disable

**Scrollbar:**
- Visible, hidden, or auto-hide

**Opacity:**
- Terminal background opacity (0–100%)

**Line Height:**
- Configurable line height multiplier

**Window:**
- Configurable startup window state (maximized by default)

---

#### Keybinds

All keyboard shortcuts are configurable in the Settings panel.

**Default Keybinds:**
| Action | Default |
|--------|---------|
| New tab | `Ctrl+Shift+T` |
| New tab (global settings) | `Ctrl+Shift+G` |
| Close tab | `Ctrl+Shift+W` |
| Next tab | `Ctrl+Tab` |
| Previous tab | `Ctrl+Shift+Tab` |
| Copy | `Ctrl+Shift+C` |
| Paste | `Ctrl+Shift+V` |
| Toggle tab bar | `Ctrl+Shift+B` |
| Jump to previous prompt | `Ctrl+Up` |
| Jump to next prompt | `Ctrl+Down` |
| Search | `Ctrl+F` |

---

#### Font Resolution Chain and User Font Override

Font resolution follows a four-tier priority chain, and emoji fonts are configured separately for color and monochrome presentation.

**Key Functionality:**
- Four-tier font resolution order: settings-supplied path > user directory (`~/.local/share/net.laser5.app.emterm/fonts/` on Linux, `%APPDATA%\net.laser5.app.emterm\fonts\` on Windows) > system fonts > bundled fonts
- Users can override a bundled font (e.g. color emoji) by placing a file in the user directory; removing it falls back to the bundled copy
- Separate `font_family_emoji_color` / `font_family_emoji_monochrome` settings fields
- Presentation-aware emoji font selection: VS16 → color, VS15 → monochrome, `Emoji_Presentation=Yes` → color, `=No` → monochrome; falls back to the opposite font if the glyph is missing

---

#### Window Maximize-on-Launch and Dock Grouping

Settings, Markdown viewer, and JSON/YAML data viewer windows launch maximized by default, and all windows group under one dock icon.

**Key Functionality:**
- Settings window launches maximized (restore size 1080×760)
- Markdown viewer launches maximized (restore size 960×720)
- JSON/YAML data viewer launches maximized (restore size 960×640)
- Image viewer is excluded from maximize-on-launch and keeps its image-fit sizing
- All windows share a single application identifier (X11 `WM_CLASS` / Wayland `app_id` = `emterm`) so GNOME/Ubuntu groups the main terminal, settings, Markdown, JSON/YAML, and image windows under one dock icon

---

#### Dialog Design System

All modal dialogs (native egui and child WebView) follow a shared Material Design 3 based design system, with the dialog tokens in `doc/UI-DESIGN-GUIDELINES.yaml` as the normative source of truth.

**Key Functionality:**
- Three dialog kinds — input, confirm, destructive-confirm — each with defined layout, keyboard, focus, and coloring rules
- Native `Dialog` builder (`src-tauri/src/ui/dialog/`) and WebView `createDialogShell()` helper construct dialogs from the same shared tokens
- Applies to all eight existing dialogs: rename window, move window, SFTP upload confirm, SFTP overwrite confirm, close-tab guard, profile selector, profile editor, SSH editor
- A drift-detection test asserts the yaml tokens, Rust constants, and CSS variables stay in sync
- Generic "OK" button labels are not used; destructive actions get error-container coloring

**Keyboard Shortcuts:**
| Key | Action |
|-----|--------|
| `Enter` (input dialogs) | Confirm, unless a text widget currently owns focus (guards IME composition) |
| `Enter` (confirm dialogs) | Confirm |
| `Enter` (destructive-confirm dialogs) | Cancel |
| `Esc` (all dialogs) | Cancel |
| `Tab` (all dialogs) | Cycle focus (inputs → primary → cancel) |

---

### Category 7: Terminal Profiles and SSH

#### Terminal Profiles

Named shell configurations that can be selected when creating new tabs.

**Key Functionality:**
- Each profile defines: name, shell path, shell arguments, environment variables (KEY=VALUE per line), working directory, and default flag
- CRUD operations: create, edit, delete, duplicate profiles
- Drag-and-drop reordering in the settings UI, for both the Profiles list and the SSH connection list (works on Linux WebKitGTK; the new order is saved)
- The settings UI has no per-profile Launch button; each profile row offers default toggle, Edit, Duplicate and Delete
- Exactly one profile can be marked as default at a time
- Profile selector modal with keyboard navigation (arrow keys, Enter, Escape)
- Configurable keybind to open the profile selector modal

**Profile Editor - SHELL/SSH Tab Switcher:**
- SHELL tab: configure local shell (path, args, env vars, working directory)
- SSH tab: select an SSH connection entry (mutually exclusive with SHELL settings)
- SSH tab is disabled when no SSH connections are registered

**Tab Creation Logic:**
- No profiles defined: creates tab using global shell settings
- Default profile set: `+` button and `Ctrl+Shift+T` use the default profile
- No default set but profiles exist: `+` button shows the profile selector modal

---

#### SSH Connection Management

SSH connections can be managed within eMterm and associated with terminal profiles.

**Key Functionality:**
- Auto-detect openssh command path on application startup from system PATH
- Parse `~/.ssh/config` to display available hosts as a read-only list
- CRUD operations for eMterm-managed SSH connection entries (host, port, user, identity file, extra args)
- SSH connections associated with profiles via the profile editor SSH tab
- SSH sessions launch as PTY sessions using the configured `ssh` command

---

#### SFTP File Upload

Files can be uploaded to the remote host by dragging and dropping them onto an SSH-connected terminal tab.

**Key Functionality:**
- Drag & drop files onto an SSH tab to upload via the system `sftp` command
- Upload confirmation dialog with editable remote destination path
- Duplicate file detection with overwrite confirmation
- Progress display in the terminal area
- Upload cancellation support
- Non-SSH tabs: dropped files paste their local paths into the terminal

**Remote Destination Default:**
- The upload dialog pre-fills the remote current working directory if available
- Remote CWD is detected via OSC 7 emitted by the remote shell
- If OSC 7 is not configured on the remote host, the destination defaults to the user's home directory

**Known Limitation (Linux Wayland):**
- File drag & drop does not work on the Wayland backend (the Linux default): winit 0.31.0-beta.2 does not ship Wayland drag-and-drop support. The drag event handlers are in place and work on the X11 backend (`EMTERM_BACKEND=x11`). Resolved by a future winit update (implementation already merged upstream)

---

### Category 8: Terminal Multiplexer

#### Terminal Multiplexer

Native terminal multiplexer integrated into eMterm, eliminating the VT100 double-parse bottleneck present when using external multiplexers. A background daemon manages PTY sessions over a Unix domain socket (Linux) or Named Pipe (Windows); the GUI receives raw PTY bytes and processes them through the existing `term_core` parser. Each mux window holds exactly one pane.

**Architecture:**
- Daemon process manages Session > Window > Pane hierarchy (one pane per window)
- GUI communicates with daemon via Unix domain socket or Named Pipe (binary framing)
- Independent `TerminalCore` instance per tab
- GUI handles prefix key and OSC sequences

**Key Functionality:**
- `emterm mux` starts the daemon (if not running) and switches the GUI to mux mode
- Detach (`prefix+Ctrl+D`) returns to host shell; daemon and PTYs survive
- `emterm mux attach` restores session with full screen state and scrollback replay
- Window management: `prefix+Ctrl+C` (new), `prefix+Ctrl+N`/`prefix+Ctrl+P` (navigate), `prefix+Ctrl+R` (rename), `prefix+Ctrl+T` (move/reorder with `[N]` position badge)
- `next-agent-window` (`prefix+Ctrl+A` by default) cycles the active window through only the windows with a reported (uncleared) agent status, in display order with wrap-around; no-op when the current tab isn't mux-attached or no window qualifies
- tmux.conf import: prefix key, keybindings, mouse
- Nesting prevention via `EMTERM_MUX=1` environment variable

**Retained prefix key actions:**
| Action | Default key (after prefix) |
|--------|---------------------------|
| `detach` | `Ctrl+D` |
| `new-window` | `Ctrl+C` |
| `next-window` | `Ctrl+N` |
| `prev-window` | `Ctrl+P` |
| `rename-window` | `Ctrl+R` |
| `move-window` | `Ctrl+T` |
| `toggle-window-sidebar` | `Ctrl+W` |
| `next-agent-window` | `Ctrl+A` |
| select window by index | `0`–`9` (not configurable) |
| `prefix-passthrough` | (prefix key again) |

**IPC Protocol:**
- Frame format: `[length: u32][type: u8][pane_id: u32][payload: variable]`
- PTY data transferred as raw bytes (no serialization)
- Control messages via bincode
- Message types: PtyOutput, PtyInput, Hello/Welcome, PaneCreated, DestroyPane, Resize, Attach/Detach/Detached, Snapshot, SnapshotRestore, SessionList, Error, PtyExited, CreateWindow, SwitchWindow, RenameWindow, DestroyWindow, Shutdown

**Window Management:**
- While attached to mux, the entire session occupies a single top tab (title `mux: <active window name>`); windows are listed in a vertical tab sidebar rather than one top tab per window (see Mux Vertical Tabs)
- Daemon streams PTY output for all windows simultaneously (not just the active one)
- Window switching is instant via snapshot replay: target window's `TerminalCore` is rebuilt from daemon snapshot
- Daemon-level OSC title propagation: daemon detects OSC 0/2 from each pane's PTY and updates `window.name` independently of GUI connection state

**Reliability:**
- Automatic recovery on daemon crash (GUI returns to normal mode)
- Per-pane ring buffer accumulates output while detached
- Daemon-side shadow grid (vt100 crate) for screen state restoration on reattach
- Bridge timeout: 5s waiting for Welcome response
- Exited pane shell processes are reaped off the daemon's async runtime with a bounded grace period and kill escalation, so no zombie/defunct process accumulates
- `emterm mux kill` sends a `Shutdown` IPC message for graceful shutdown

---

#### Mux Vertical Tabs

The mux window list is rendered as a vertical tab sidebar (native egui) instead of one top tab per window. The top tab bar shows a single consolidated tab titled `mux: <active window name>`, tracking OSC title rewrites of the active window.

**Key Functionality:**
- Sidebar entries show window number, window name, and an active mark on the currently active window; flat list, no nesting, no bell/activity indicators
- Click a sidebar entry to switch the active mux window (same effect as the previous top-tab click switch)
- Sidebar is shown only while the mux-attached top tab is active; local (non-mux) tabs are unaffected
- Sidebar width is a dynamically computed fixed value (roughly 20-25% of the app width, no drag resize); the list scrolls when entries exceed the available height
- Persistent mode: fixed panel on the right edge of the terminal area, always fully opaque; window switching and its own presence cause no PTY resize beyond the one triggered by switching between a mux-attached tab and a local tab (all tabs share one terminal grid)
- Overlay mode (default): right-edge overlay open on startup and again after any detach → reattach, toggled by the `toggle-window-sidebar` mux prefix action (default `Ctrl+Z Ctrl+W`), rebindable via `settings.mux.keybinds`; toggling causes no PTY resize
- Overlay auto-dim: the overlay card (fill, row text, badges, icons, and shadow together) renders at full opacity while the pointer hovers it or within 3 seconds of a mux window switch (keyboard or row click), and fades to 35% opacity over 200ms once neither condition holds; no repaint is requested once settled at either opacity
- Placement setting `mux.window_sidebar_overlay` (default `true` = overlay, `false` = persistent); switching the setting triggers exactly one PTY resize

---

#### Mux Inband Protocol

Control messages between GUI and mux daemon travel over the PTY stream via APC escape sequences. The `emterm mux` command acts as a bridge process between the GUI PTY and the daemon's Unix socket.

**Architecture:**
```
GUI (native) <-- APC over PTY --> emterm mux (bridge) <-- Unix socket --> daemon
```

**APC Message Format:**
```
ESC _ emterm-mux;<base64(frame_body)> ST
```
- Frame body reuses the existing binary frame format: `[type: u8][pane_id: u32][payload]`
- Normal keyboard input is written directly to PTY (not wrapped in APC)

**Windows Transport (ConPTY asymmetric handling):**
- Bridge to GUI (output): OSC 9999 format — APC is stripped by ConPTY
- GUI to bridge (input): Plaintext format (`EMUX;<base64>\n`) — only printable ASCII passes through ConPTY
- Transport is auto-negotiated from the first message received on bridge stdin

---

#### Mux CLI Commands

Additional CLI subcommands for scripted mux session control.

**`emterm mux new-window`:**
```bash
emterm mux new-window [OPTIONS]
  -n, --name <NAME>       Window name (displayed in tab bar)
  -c, --command <COMMAND> Initial command to run in the new window
```

**`emterm mux send-keys`:**
```bash
emterm mux send-keys [OPTIONS]
  -t, --target <INDEX>    Target window index (0-based, default: active window)
```

**`emterm mux script`:**
```bash
emterm mux script
```
- Starts the mux daemon if not already running, then exits (does not attach a bridge)
- Idempotent: safe to call multiple times; exits successfully if daemon is already running

**`emterm mux kill`:**
```bash
emterm mux kill
```
- Sends a `Shutdown` IPC message to the daemon via Unix socket / Named Pipe
- Daemon performs graceful shutdown: terminates all PTY subprocesses, removes socket file, exits

**Examples:**
```bash
# Open editor in a named window
emterm mux new-window -n editor -c "nvim"

# Send a command to window 0 (Enter = \r)
printf 'glances\r' | emterm mux send-keys -t 0

# Script-based workspace initialization
emterm mux script
emterm mux new-window -n editor -c "nvim"
emterm mux new-window -n monitor -c "glances"
emterm mux  # attach from GUI

# Terminate the mux daemon and all sessions
emterm mux kill
```

---

#### Mux Agent Status and Agent API

Panes report the state of an AI agent running in them via an OSC 777 sequence; eMterm aggregates these into tab/window badges and OS notifications, and exposes a read/send/wait API over the mux daemon socket so agents can coordinate with other panes.

**Key Functionality:**
- OSC sequence: `OSC 777;emterm;agent-status;v=1;state=<idle|working|blocked|done>[;name=<name>]` (set) and `...;agent-status;clear`; affects only the originating pane
- CLI: `emterm agent-status <idle|working|blocked|done> [--name <name>]` and `emterm agent-status clear`; available in both the GUI and CLI-only build
- Daemon stores per-pane `state`, `name`, and a monotonically increasing `revision`; state is discarded on pane exit and never persisted
- Agent-status OSC is stripped from scrollback/snapshot replay; states resync after reattach via replay-derived updates without firing a notification
- Tab/window list badges aggregate per-pane state with priority: blocked > unseen done > working > seen done > idle; each state renders as an emoji badge — working ⚡, idle 💤, blocked ❓ (unseen) / ❔ (seen), done ✅ (unseen) / 💤 (seen, same badge as idle) — falling back to a plain circle indicator if the emoji texture fails to load
- Badge auto-clear: if a pane's shell returns to an interactive prompt (detected via an OSC 133 command-end mark followed by a prompt-start mark) after a status was set without an explicit `clear`/`done` report, the badge clears automatically; applies to both plain tabs and mux panes; panes whose shell does not emit OSC 133 do not auto-clear
- Badge auto-clear and OSC 7501 record expiry consider only live, main-screen OSC 133 marks; marks emitted on the alternate screen are ignored
- The status bar carries no agent-status summary by default; the `{agent_status}` template variable can show the active tab's aggregate state
- OS notification on real transitions to blocked/done; suppressed for same-state re-reports, name-only changes, and replay; rate-limited; gated by a dedicated agent-notification setting (default on) plus the global notification setting
- Notifications for a visible pane (the focused window's active tab) fire by default (`agent_notify_visible_pane`, default on); turning it off restores suppression for visible panes while non-visible panes are unaffected
- Settings > Agent category holds independent per-event notification toggles (`agent_notify_on_done`, `agent_notify_on_blocked`) and the visible-pane toggle (`agent_notify_visible_pane`), all default on; existing `settings.json` files without these keys deserialize with the defaults
- Agent-status state is scoped per mux connection, so one eMterm process attached to multiple mux daemons keeps each daemon's panes separate; state (including the rate-limit and public-pane-id bookkeeping) is released when a tab detaches from mux mode
- Public opaque, non-reusable pane IDs; `EMTERM_PANE_ID` is injected into each mux pane's environment for `--pane current` resolution
- The agent-notification rate-limit key for a mux pane is derived only from the connection scope and the wire pane id (`mux:<scope>:<pane_id>`), never from a daemon-supplied public pane id, so a daemon cannot alias two panes onto one throttle bucket or evade a cooldown by rotating the id; expired rate-limit entries are pruned so the table stays bounded over a long-running session

**Agent-Facing CLI Commands:**
```bash
emterm mux read --pane <id|current> [--lines N]
  # Returns the pane's tail rendered rows as ANSI-stripped plain text

emterm mux send --pane <id|current> (--text <text> | --stdin)
  # Writes UTF-8 verbatim to the pane's PTY (no implicit Enter, no key interpretation)

emterm mux wait --pane <id|current> --state <state[,state...]> [--timeout <sec>] [--after <revision>]
  # Waits for a pane to reach one of the given states (level-triggered)
```

---

#### Program Status Protocol (OSC 7501)

Panes also report agent state via OSC 7501 (Program Status Protocol draft 0.3), so agents that implement the protocol are shown without any eMterm-specific hook. The OSC 7501 state is composed with the OSC 777 state per pane; OSC 777 behavior is unchanged.

**Key Functionality:**
- Sequence: `OSC 7501 ; <body> BEL|ST`; the body is `key=value` pairs joined by `:` (key `[a-z]+`, value `[A-Za-z0-9_.,+/=-]*`). Malformed pairs are skipped, unknown keys ignored, duplicate keys resolved last-wins
- State values: `idle`, `working`, `done`, `blocked`, `error`, `clear`. A non-clear report fully replaces the record of its `id`; `clear` removes the record and its descendants, or all records when no `id` is given
- Optional keys: `id` (hierarchical, segments `[A-Za-z0-9_.+-]{1,32}`, up to 8 levels, 128 bytes), `kind` (`permission|question|auth`, kept only for `blocked`), `progress` (0-100, kept only for `working`/`blocked`), `app`, `title` and `msg` (base64 UTF-8). A record without `app` inherits the nearest ancestor's `app`. `kind`, `progress` and `msg` are parsed but not displayed
- Discard rules: reports over 4096 bytes (the whole sequence as received, including leading zeros in the OSC number), `title` over 256 encoded / 192 decoded bytes, `msg` over 2732 encoded / 2048 decoded bytes, invalid base64, non-UTF-8 or control characters in decoded text are rejected as a whole. Missing/unknown `state` or invalid `id` is ignored
- Up to 256 records per tab or mux pane; the least recently updated record is evicted first
- Lifetime: a live, main-screen OSC 133 `A` removes `working`/`blocked`/`idle` records; `done` and `error` remain until `clear`, RIS, or tab/pane close. RIS removes all records; DECSTR and alternate-screen switches keep them
- Query: `OSC 7501 ; ? ST` is answered with `OSC 7501 ; ?` using the same terminator; queries do not change records
- Composition: the pane state shown by badges, the mux sidebar, notifications, the status bar and the mux agent API is the OSC 777 state composed with the aggregate of all OSC 7501 records
- New `error` state: unseen/seen handling follows `done`; aggregate priority is blocked > unseen error > unseen done > working > seen error > seen done > idle; badge uses U+274C (unseen) or the idle badge (seen) with the md3 error color
- Notifications fire on transitions to blocked/done/error; `error` is controlled by `agent_notify_on_done` (no new setting). The notification name is the sanitized `title` of the deciding record (control and invisible characters removed, truncated to 80 characters), else the inherited `app`, else the OSC 777 name, else the default name
- Status bar template variable `{agent_status}`: the active tab's aggregate state word (`idle|working|blocked|done|error`), empty when no state; not part of the default templates
- Mux: the daemon parses OSC 7501 in the same ordered feed as OSC 777 and OSC 133 and keeps records regardless of GUI connection; OSC 7501 reports and queries are stripped from scrollback/snapshot replay (resync via replay-derived updates without notification); the GUI discards OSC 7501 found in mux inner content; the daemon clears a pane's records on RIS
- `emterm mux wait` accepts `error`; `WaitAgentState` targets the composed pane state; no API for querying OSC 7501 records is provided
- Plain tabs and mux panes recognize the sequence by the same rules: the same byte stream leaves both with the same record table, independent of PTY read boundaries, including across alternate-screen switches, RIS and OSC strings aborted by ESC
- mux daemon hot-upgrade hands off every pane's OSC 7501 records and their update order; for exited panes the records, the OSC 777 state and the revision number are captured at the same point in time
- The parser and record table do not depend on the `gui` feature and build under `--no-default-features`

---

#### Mux Output Throughput

Batch processing optimizations for high-frequency PTY output in the mux pipeline.

**Daemon-side (mux-output-throughput):**
- `select!` loop drains accumulated PTY output chunks via `try_recv()` (up to 64 chunks per batch)
- Consecutive chunks from the same pane are merged into a single frame before IPC transfer
- `biased` select!: client messages (PtyInput) take priority over PTY output processing
- `feed()` + `flush()` pattern reduces syscall overhead

**Client-side coalescing (mux-client-coalesce):**
- Consecutive active-pane `PtyOutput` inner payloads within a single `pump` are concatenated into a single buffer
- Flushed as a single `process_pty_data_fully` call (reduces parse invocations from ~1400 to a few per pump)
- Control messages flush the buffer before handling (preserves ordering)
- Device-query frames (DSR, DA, XTWINOPS) are excluded from coalescing to preserve response ordering
- Non-active-pane frames and frames arriving during a pending switch use the legacy per-frame path
- Switching mux windows/tabs while another pane produces very high-volume output (e.g. `seq 1 10000000`) no longer deadlocks the daemon connection; input keeps working for every pane on that connection, and a stalled high-output window no longer drags down others sharing its connection

---

#### Mux Scroll Isolation and Per-Pane Scroll Position

Scroll position, displayed content, and scrollback history are isolated per native tab and per mux pane.

**Key Functionality:**
- **On-demand snapshot includes scrollback (FR1):** `RequestPaneSnapshot` response carries the target pane's full scrollback; the client replays it so past output is scrollable immediately after switching (no detach→re-attach required)
- **Full redraw on switch (FR2):** On tab/pane switch, the terminal area is fully re-rendered to clear residual rows from the previous unit
- **Per-unit scroll position (FR3):** Scroll position is stored per native tab and per mux pane; switching saves the outgoing unit's position and restores the incoming unit's saved position

---

#### Mux Off-Thread Snapshot Replay

On pane/window switch, the snapshot payload (up to ~2 MiB) is reparsed on a worker thread instead of blocking the winit event loop.

**Key Functionality:**
- Snapshots below the threshold (default 64 KiB) are reparsed synchronously on the main thread (fast path, no gap)
- Large snapshots are dispatched to a one-shot worker thread; the completed `TerminalCore` is moved back to the main thread on swap
- During the pending switch, the outgoing pane stays displayed (no blank frame)
- Live `PtyOutput` arriving during the pending switch is queued and applied in order after the swap
- Rapid re-switching (FR5): only the most recent target's core is swapped in; intermediate results are discarded
- Grid resize during a pending switch supersedes the in-flight parse (stale-sized core is never swapped in)
- Worker failure falls back to synchronous main-thread reparse

---

#### Mux Snapshot Scrollback Restore

For snapshots at or above the off-thread threshold (64 KiB), the initial fast swap leaves scrollback empty; a second background pass reparses the same payload with scrollback compression enabled and merges the result into the live core.

**Key Functionality:**
- A second worker thread reparses the snapshot payload with the bypass disabled and reports the result over a channel
- The reparsed scrollback is merged into the live `TerminalCore`, trimming any trailing rows already present from live PTY output received during the second pass
- A new switch on the same tab, a grid resize, or app shutdown cancels an in-flight restore; superseded results are discarded and never merged
- Below the 64 KiB threshold, no second pass is scheduled — the synchronous replay path already populates scrollback directly

---

#### Snapshot Replay Performance (scrollback-bypass)

Tab-switch replay time is reduced by bypassing SlimCell scrollback compression during `build_from_snapshot`.

**Key Functionality:**
- `TerminalCore` enters an internal "replay-mode bypass" inside `ring_push_blank` that skips per-row SlimCell intern + scrollback-deque push/pop hot loop
- Observable bookkeeping (`scrollback_evicted_total`, `get_scrollback_length()` for mark stamping) is maintained byte-identically
- After the payload is drained, the bypass is turned off and subsequent live PTY output accumulates scrollback normally
- Reduces 2 MiB tab-switch replay from ~4040 ms to < 100 ms in benchmarks

---

#### Snapshot Routing via MessageType::Snapshot

The daemon routes `RequestPaneSnapshot` replies through `MessageType::Snapshot` instead of `MessageType::PtyOutput`, enabling the `build_from_snapshot + scrollback_bypass` fast path.

**Key Functionality:**
- `handle_request_pane_snapshot` sends the assembled snapshot as `MessageType::Snapshot` (was: `PtyOutput`)
- Client `apply_mux_message` dispatches to the existing `Snapshot | SnapshotRestore` arm, selecting between off-thread replay (≥ 64 KiB) and synchronous path (< 64 KiB)
- Ordering invariants against concurrent PTY output are preserved via channel serialization
- Version-skew compatibility: new client × old daemon falls back to live-input path (functional, no perf improvement); new daemon × old client uses the existing `Snapshot` arm

---

#### Mux Snapshot Main-Buffer Screen Omission

On mux pane snapshot restore, the daemon vt100 `contents_formatted()` screen dump is omitted from the snapshot bytes when the pane is on the main buffer and its per-pane scrollback ring has not wrapped (no evicted bytes). The client's `term_core` reconstructs the main-buffer viewport by replaying scrollback bytes alone. When the ring has wrapped, the daemon appends the shadow parser's screen dump after the scrollback replay, so lines written only once (e.g. `top`'s column header) survive a tab switch, reattach, or visibility resume.

**Key Functionality:**
- Main-buffer snapshot layout (ring not wrapped): `SNAPSHOT_CLEAR_HOME` + stripped scrollback + `ESC[?1049l` (no screen dump)
- Main-buffer snapshot layout (ring wrapped): the same layout followed by a dump block — the shadow parser's screen drawn under a normalized scroll region and origin mode, then the scroll region, origin mode, cursor position (including a pending wrap), and SGR state restored to what the preceding scrollback replay established
- Alt-screen snapshot layout: `SNAPSHOT_CLEAR_HOME` + stripped scrollback + screen dump + `ESC[?1049h`; the screen dump carries OSC 8 links and input modes (see Mux Alt-Screen State Restore)
- Eliminates progress-bar corruption (e.g. apt progress glyphs bleeding into wrong rows) after same-tab click, cross-tab switch, window switch, or reattach
- Alt-screen TUIs (vim, htop, less, man) continue to restore cleanly via the screen dump path
- Rationale: main-buffer scrollback contains the full PTY byte history including DECSTBM region toggles; alt-screen output is not written to scrollback, so the daemon vt100 dump is the only restoration source for TUIs. Once the ring has wrapped, the evicted scrollback bytes can no longer supply a once-written line, so the shadow parser's dump supplies it instead.
- If the dump-block probe fails, or the screen is empty, the snapshot falls back to the non-wrapped layout
- The GUI tab reports its own `term_core` scrollback capacity to the daemon; the daemon's replay-state probe runs at `min(reported capacity, 10,000)` (10,000 when unreported), so the restored cursor position and state stay correct regardless of the client's `scrollback_lines` setting

---

#### Mux Segment-Bounded Scrollback Replay

Fixes line-content mixing that could appear after a mux window/tab switch when a pane was resized while output was in flight. The daemon-side scrollback ring buffer records a dimension marker at each pane resize; replay resizes the reconstruction core at each marker instead of replaying every recorded byte into one fixed-size core.

**Key Functionality:**
- The scrollback ring buffer tracks a bounded queue of dimension markers (byte offset + rows/cols) alongside the raw byte ring, recording every pane resize
- Snapshot assembly exposes the recorded byte ranges as segments, each carrying the dimensions its bytes were produced at
- Client replay resizes the reconstruction core to each segment's dimensions before replaying that segment's bytes, keeping the coordinate system consistent with how the bytes were produced
- Marker count and cumulative replay cost are capped so a resize storm cannot make replay latency or snapshot size unbounded
- Bounded trade-off: once more resizes occur between switches than the marker cap holds, the oldest excess markers are evicted and their span replays at the caller's target dimensions instead of its own, which can still mix a small number of rows in that specific scenario
- A bypass fast path applies when the scrollback's marker-cluster shape stays within a bounded segment count, restoring tens-of-milliseconds replay latency for panes with large accumulated scrollback and near-tail resize markers instead of an ~800-1000ms full reconstruction; ordinary switches, a resize racing an in-flight switch, and repeated switches to the same pane are unaffected
- Mux panes are not resized as a group before the status bar's row count has settled on GUI startup/reattach, removing an upstream cause of resize-marker accumulation near the scrollback tail

---

#### Mux Snapshot Device-Query Stripping

Response-producing CSI device queries (DA1/DA2, DSR, XTWINOPS size reports, DECRPM) baked into scrollback are stripped from snapshot bytes at daemon-side assembly time, so the GUI's PTY-output parser does not synthesize stale replies to historic queries on reattach.

**Key Functionality:**
- The daemon-side scrollback filter removes complete CSI sequences that would produce a device response in `term_core`: DA1 (`CSI c` / `CSI ? c`), DA2 (`CSI > c`), DSR/CPR (`CSI 5n` / `CSI 6n`), XTWINOPS size reports (`CSI 14t` / `16t` / `18t`), and DECRPM (`CSI ? ... $p`)
- Non-query CSI sequences (title-stack, DECSTR, DECSCL, tertiary DA, unknown-mode DSR, etc.) are preserved byte-for-byte
- An incomplete CSI sequence at the end of the buffer is preserved unchanged
- Eliminates stray device-query text (e.g. `65;1;4;22c`) appearing in the shell prompt after detach → attach

**Join and Cut Closure:**
- When the strip removes a construct, the bytes before and after it are never joined into an escape, CSI query (CPR and similar), RIS or OSC color query (OSC 4/10/11/12 `?`) that the raw stream did not form; a closing byte (DEL inside a CSI or after a lone ESC, `ESC` + `CAN` inside an open OSC/DCS/APC body) is written at the removal point
- The scrollback write filter carries its end state (Ground / Escape / Designator / Csi / open string body) across PTY reads, so output is independent of where reads are split; the closure at a cut is decided from the state after stripping
- When the filter's pending run overflows (512 KiB), a trailing lone ESC is held for the next read, and an open OSC/DCS/APC body left in the ring is closed at a later cut, so snapshot replay matches what the client displayed
- A Kitty APC / SIXEL DCS body aborted by `ESC` + any byte (including `CAN`) is removed up to the aborting ESC, and text written after it is shown on replay
- Scanning is linear in input length (including repeated non-SIXEL DCS introducers)
- The vt100 shadow consumers (`ReadPane` row rendering and restored-pane replay) receive a copy in which DEL inside a CSI or after a lone ESC is replaced by CAN; the ring and the client replay bytes are unchanged

---

#### Mux Alt-Screen State Restore

After a window switch, reattach, visibility resume or hot upgrade, a pane on the alternate screen keeps its OSC 8 hyperlinks and the input modes its application enabled.

**Input modes:**
- Restored: application keypad, application cursor keys (DECCKM), bracketed paste (2004), the mouse reporting mode (the last enabled of 1000 / 1002 / 1003) and SGR mouse encoding (1006)
- Modes of the previously shown pane do not remain on a pane that enabled none
- Focus reporting (1004) and alternate scroll (1007) are not restored
- Main-screen dumps carry no input mode sequences

**OSC 8 hyperlinks:**
- The daemon tracks the link (URI and parameters) of every alternate-screen cell alongside the shadow parser; text, colors and cursor position of the restored screen are unaffected
- The open/closed link state at the time of the snapshot carries over to output that follows the restore
- A link is not tracked when its parameters plus URI exceed 8 KiB, contain control characters or are not valid UTF-8
- The screen is restored without links when the dump with links would exceed 8 MiB, or when link tracking is out of step with the shadow parser; after a tracking failure, links return from the next `ESC[?1049h` or RIS
- URIs are not written to the log

---

#### Mux Snapshot Output Boundary

The daemon splits each pane's output at a single boundary shared by the shadow parser, the scrollback ring and snapshot capture, so output already contained in a snapshot is never applied a second time after tab switch, reattach or visibility resume.

**Key Functionality:**
- Each PTY read chunk gets a monotonically increasing per-pane sequence number (daemon-internal; not part of the snapshot bytes or the `mux_ipc` wire format, and not carried through hot upgrade)
- Shadow-parser update, ring write and sequence assignment happen under one per-pane capture exclusion; all four snapshot paths (visible reattach, visibility resume, on-demand snapshot, deferred resume) read the ring, shadow state and last sequence under the same exclusion, so no chunk appears only in the shadow dump; `MuxPane::resize` records its dimension marker and resizes the shadow parser under it too
- The last sequence a snapshot captured is recorded together with the destination that receives the snapshot; chunks at or below that sequence are not forwarded to that destination after the snapshot, including a chunk waiting in `blocking_send` on a full channel. Chunks above the boundary and the PTY-EOF empty chunk are always forwarded; no boundary is recorded when no snapshot is sent (size limit exceeded, hidden reattach)
- A boundary recorded for one destination never suppresses forwarding to another destination
- Lock order is `output_target` → capture exclusion → ring / shadow parser; no `blocking_send` while holding `output_target`; snapshot assembly, encoding and sending run outside the capture exclusion
- Snapshot bytes and the `mux_ipc` wire format are unchanged

**Side effects of a suppressed chunk:**
- Only forwarding is suppressed; shadow update, ring write, title (OSC 0/2), agent-status, OSC 133 marks, OSC 7 cwd and probe logging run as for any other chunk
- OSC 9 desktop notifications in the chunk fire exactly once through the same notification handling as the Detached path (never twice when an OSC 9 spans a suppressed and a following chunk)
- Terminal queries (DSR, DA, color queries, ...) in the suppressed chunk that the snapshot bytes do not retain are re-sent once, after the snapshot and before the next chunk, in original order, as ordinary `PtyOutput` chunks; the client answers each once
- A control sequence, UTF-8 character or write-filter pending candidate left incomplete at the end of the suppressed chunk is handled so its continuation in the next chunk is processed once by the client and never shown as text or a replacement character
- Viewer launches (OSC 777 emterm markdown / json / yaml, OSC 9999 emterm-md) completed in the suppressed chunk are re-sent once after the snapshot; inline images (Kitty APC, SIXEL DCS) and OSC 777 image are not re-sent (known loss)

---

#### Mux Suppressed-Output Client Parity

The replacement output for a suppressed chunk (queries, viewer launches, incomplete tail) and the scrollback write filter follow the same parse transitions as the client (`term_core` parser and the GUI theme's response generation), so the client reaches the same state as it would have without suppression.

**Key Functionality:**
- Scan transitions match the client: ESC inside OSC/DCS/APC aborts the string (or completes it with `ESC \`), `ESC X` / `ESC ^` start no string, `ESC (` / `ESC )` consume the next byte as a designator (even ESC), `ESC ESC` stays in Escape, C0 inside CSI executes and ESC aborts CSI, OSC numbers accumulate decimal digits up to the first `;`, color queries (OSC 4 / 10 / 11 / 12) are answered per `?` item
- A trailing ESC in an OSC/DCS/APC body is treated as incomplete and retained from the sequence start; an incomplete CSI tail is re-sent without C0 controls
- The reader's normal path only compares sequence numbers and keeps a bounded copy (256 bytes) of the previous chunk's tail; parsing, extraction and tail assembly run only for suppressed chunks; the scan is a single bounded pass that never panics, and an empty replacement output is never sent as an empty chunk
- The tail retention window never restarts at an ESC that may sit in a designator slot; `ScrollbackWriteFilter` carries an awaiting-designator state across reads so split input yields the same emitted bytes and `pending` as a single call, and treats a removed screen-switch sequence (47 / 1047 / 1049) as closing an in-progress OSC/DCS/APC
- Color queries completed in a main-screen (ring-written) range of a suppressed chunk are re-sent like CSI queries; the pending-based scan exclusion covers only the range of the original chunk that corresponds to `pending`, so queries and viewer launches in intervening alternate-screen ranges are delivered
- Sequences carried over in the write filter's `pending` that complete inside the suppressed chunk (viewer launches, color queries) are handed over with their position in the original chunk and delivered once, in original order, regardless of the retention window length; identical distinct launches are each delivered
- OSC number recovery and viewer-launch identification live in one layer independent of `mux::ipc` and the `gui` feature, shared by scrollback stripping and replacement-output extraction (leading-zero numbers such as `0777` / `09999` and non-digit prefixes before the first `;` are now stripped from ring and snapshot; numbers above u16 are not identified)
- The boundary record carries the trailing parse state of the snapshot actually generated for that destination, so an incomplete tail the snapshot already left the client in (mid UTF-8, after `ESC (` / `ESC )`, incomplete CSI) is not re-sent; when queries coexist with such a tail, the leading query ESC is not consumed as a designator and subsequent chunks parse as in the raw stream
- Visibility-resume snapshots restore the client's screen mode (main / alternate) to match the shadow parser at capture time; reattach and on-demand snapshot bytes are unchanged
- `EvalResult::ResumeWithSnapshot` is removed; only `resume_pane_with_permit` moves a pane from Detached to Connected

---

#### Mux Bridge Scrollback-Capacity Resend

The mux bridge remembers the last valid `ClientScrollbackCapacity` report and resends it after an upgrade-driven reconnect, so the new daemon connection keeps the reported probe capacity instead of falling back to the default 10,000 lines.

**Key Functionality:**
- Only a frame whose payload is exactly 4 bytes is stored as the last capacity; a length-invalid frame never overwrites the last valid value
- Every `ClientScrollbackCapacity` frame is still forwarded to the daemon unchanged, including length-invalid ones
- The bridge does not interpret the value (no clamping or substitution; 0 is stored as-is)
- After `reconnect_and_reattach`, the stored body is resent to the new daemon connection

---

#### Mux Detached Pane Exit Reap

Pane cleanup (reap) is performed whenever the PTY dies, regardless of attach state.

**Key Functionality:**
- A dedicated pane-exit notification channel from per-pane reader threads to a daemon-level receiver task
- When a shell dies while detached, the reader thread notifies the daemon via this channel
- The daemon reaps the pane via `handle_destroy_pane` independently of whether a GUI client is connected
- Restores the "all sessions empty → daemon auto-shutdown" invariant for the detach case
- The existing `Connected` empty-chunk path (`PtyExited` to client) is preserved for client UI teardown
- Wired on both Unix-socket and Windows-named-pipe daemon run loops

---

#### Mux Daemon Hot Upgrade

`emterm mux upgrade` replaces the running daemon process in place via `execve()` instead of shutting it down and respawning, so every pane's shell keeps running through an eMterm binary update.

**Key Functionality:**
- `emterm mux upgrade` connects to the running daemon, requests an upgrade, and reports the outcome once the upgraded daemon is reachable again
- PTY master file descriptors and the listen socket survive `execve` (`FD_CLOEXEC` cleared beforehand), so pane shells never see a hangup and keep their PIDs
- Session/window/pane state (titles, cwd, scrollback, agent status, ID allocation counters, incarnation token) is handed off through a versioned, `0600`-mode state file, unlinked after restore
- Before `execve`, the old daemon probes the new binary's handoff-schema version and aborts the upgrade — old daemon keeps running — on any schema incompatibility, state-write failure, or FD-preparation failure
- If `execve` itself fails, the process restores from the handoff document it just wrote and keeps serving in place
- Attached clients receive an `Upgrading` notice and reconnect automatically to the same session
- `emterm mux attach` and plain `emterm mux` both recover from a protocol-mismatched (legacy) running daemon by attempting a hot upgrade first, falling back to shutdown-then-respawn only when the running daemon does not support it
- The daemon also detects a binary-version mismatch automatically on `emterm mux attach` and on `emterm mux` startup, by comparing its running binary identity against the currently installed binary (including when `/proc/<pid>/exe` reads as deleted), and self-triggers the same hot-upgrade path with no manual `emterm mux upgrade` needed; an identical binary triggers no replacement; against an older daemon that lacks hot-upgrade support, a warning is shown before falling back to the existing (pane-destroying) recovery path
- Alt-screen state (e.g. Claude Code, other ncurses TUIs) is carried across the hot-upgrade handoff, so a reattach after upgrade replays the actual alternate-screen content instead of pre-alt-screen scrollback fragments; hot-upgrade also succeeds when the install directory is group-writable by a private per-user group (e.g. the default Debian/Ubuntu umask), while remaining refused for any world-writable or shared-group path
- Unix-only; `emterm mux upgrade` reports hot-upgrade as unsupported on Windows

---

#### Windows Mux Support

Mux functionality on Windows using Named Pipes for IPC, replacing Unix domain sockets.

**Key Functionality:**
- Named Pipe server at `\\.\pipe\emterm-mux-default` with `PIPE_REJECT_REMOTE_CLIENTS`
- Daemon spawned with `CREATE_NEW_PROCESS_GROUP | DETACHED_PROCESS` flags (survives terminal closure)
- Bridge sets console to `ENABLE_VIRTUAL_TERMINAL_INPUT` via Windows Console API
- Stale pipe detection via connection attempt to verify daemon liveness
- All shared logic (session management, IPC protocol, handlers, reattach) remains platform-agnostic

---

#### Status Bar

A configurable status bar displayed at the bottom of the application window, outside the terminal screen area. Default OFF.

**Key Functionality:**
- Toggle enable/disable in Settings (default: OFF)
- Three-layer structure: OSC layer, Application line 1, Application line 2 — each hidden when its resolved content is empty
- Each layer has left and right sections; maximum 3 lines total
- When all three layers are empty, the status-bar panel occupies zero height and the terminal grid regains the full height
- Template variables: `{time}`, `{cwd}`, `{git_branch}`, `{cmd:name}`, `{agent_status}`
- Default display: Application line 1 left = `{time}`, right = `{cwd}`
- Custom commands: user-defined executables with `interval_ms` refresh rate, referenced as `{cmd:name}`
- Git branch color: clean (green), dirty (yellow), untracked only (dim)
- OSC 777 protocol for external content injection: `set;left;content`, `set;right;content`, `clear`, `show`, `hide`
- OSC layer content: all HTML tags stripped (XSS prevention); template content supports full HTML
- Status bar remains visible in mux mode

**OSC Protocol:**
```
ESC ] 777 ; statusbar ; <command> ST
```
Commands: `set;left;<content>`, `set;right;<content>`, `clear`, `clear;left`, `clear;right`, `show`, `hide`

**Settings:**
| Setting | Default |
|---------|---------|
| `statusbar_enabled` | `false` |
| `statusbar_app_line1_left` | `"{time}"` |
| `statusbar_app_line1_right` | `"{cwd}"` |
| `statusbar_app_line2_left` | `""` |
| `statusbar_app_line2_right` | `""` |
| `statusbar_time_format` | `"HH:mm:ss"` |
| `statusbar_font_size` | `null` (uses UI default) |

**Custom Command Security:**
- Only a single executable path is accepted (no arguments, no shell substitution)
- `~/` is expanded to the home directory
- On Windows, PE executables run directly; script files require a shebang (`#!`) line specifying the interpreter

---

### Category 9: WSL Support (Windows)

#### WSL Profile Support

Windows Subsystem for Linux (WSL) distribution detection and profile integration. All WSL-related UI is hidden on Linux.

**Key Functionality:**
- Detect installed WSL distributions via `wsl.exe --list --quiet`
- Import distributions into eMterm settings with CRUD management
- Profile editor gains a WSL tab (Shell | SSH | WSL) on Windows
- WSL profiles launch `wsl.exe -d <distro>` as a PTY session
- `wsl_distro_name` field on Profile struct; mutually exclusive with shell/SSH settings

---

### Category 10: CLI-Only Build

#### CLI-Only Build

The CLI commands (`emterm image`, `emterm markdown`, `emterm json`, `emterm yaml`) can be built without GUI dependencies for headless server deployment.

**Key Functionality:**
- `gui` Cargo feature flag controls GUI dependencies (winit, wgpu, wry, swash, etc.)
- `--no-default-features` produces a lightweight CLI binary without any GUI libraries
- Enables building on servers without GTK / WebKit / GPU dependencies
- `EMTERM_CLI_ONLY=1 make dpkg` workflow for CLI-only package generation
- CLI deb package (`emterm-cli`) depends only on libc6
- The mux subsystem (daemon / bridge / CLI / PTY) is included in the CLI-only build, so `emterm mux --daemon` can run on headless SSH hosts without GUI dependencies; GUI-only mux UI pieces remain gated behind `gui`

---

### Category 11: Internationalization

#### English and Japanese Support

Full internationalization for the application UI.

**Key Functionality:**
- Backend (Rust): `crate::i18n` module with Locale + inline `t(ja, en)` pattern
- Frontend (TypeScript, child WebViews): Custom i18n module with locale files
- Language follows OS locale (auto-detect) or explicit setting
- All UI strings, settings labels, error messages, and validation text are localized

---

#### Unicode and Emoji Width

Correct character width calculation for Unicode 17.0 and Emoji 17.0.

**Key Functionality:**
- East Asian Width property for CJK wide characters
- ZWJ (Zero Width Joiner) sequence support for multi-codepoint emoji
- Emoji 17.0 character table
- Width calculated in `term_core` (pure Rust, no WASM)

---

### Category 12: Reliability

#### Binary-Mismatch Restart Toast

Detects, on a failed self-spawn, that the running binary no longer matches the on-disk binary (e.g. after `apt`/`dpkg` replaces it while eMterm is still running) and prompts the user to restart. Linux only.

**Key Functionality:**
- eMterm launches its settings panel, viewers, and mux daemon by re-executing itself via `current_exe()`; after the on-disk binary is replaced, `current_exe()` resolves to a deleted inode and the self-spawn fails with `ENOENT`
- Detection compares the startup baseline `(device, inode)` against the current on-disk file; a mismatch is confirmed reactively, only on a failed self-spawn
- A top-right toast on the main window prompts the user to restart, auto-dismissing after 4 seconds
- Toast text is localized (ja/en)
- A failed self-spawn never blocks or affects terminal rendering/input

---

#### Windows Application Icon and Shell Exit Reliability

On Windows, the application icon is embedded in the `.exe` resource and applied to all windows, and a child-process watcher ensures a naturally-exiting shell reliably closes its tab. Windows only; Linux unchanged.

**Key Functionality:**
- `.exe` PE resource icon via build script; the winit main window and wry child windows (settings, Markdown, data viewer) all display the icon
- Icon decode failure logs a warning and falls back to no icon
- A watcher thread on `PtySession` detects shell exit via `Child::wait()` and drives the existing `PtyEvent::Exited` → tab-close chain (e.g. `exit`, Ctrl+D)
- Exactly one exit event per session: X-button close and natural shell exit converge on the same path

---

#### Linux Backend Selection (Wayland Native)

eMterm's Linux windowing backend defaults to winit's automatic selection, which prefers Wayland, instead of forcing X11 whenever both `WAYLAND_DISPLAY` and `DISPLAY` are set. X11 remains available as an explicit opt-in.

**Key Functionality:**
- No `EMTERM_BACKEND` (or an unrecognized value): winit auto-selects, preferring Wayland
- `EMTERM_BACKEND=wayland`: forces Wayland
- `EMTERM_BACKEND=x11`: forces X11 when `DISPLAY` is set
- `WindowEvent::KeyboardInput` events with `is_synthetic == true` are not forwarded to PTY write or keybinding dispatch, on any backend — closing an Xwayland application no longer leaks a stray keypress into eMterm
- File drag-and-drop uses winit's `DragEntered`/`DragMoved`/`DragDropped`/`DragLeft` events, feeding the same SFTP upload entry point (see [SFTP File Upload](#sftp-file-upload) for the current Wayland drag-and-drop limitation)

---

#### Desktop Notification Delivery

Desktop notifications (OSC 9, tab activity, agent status) are dispatched from a dedicated worker thread rather than the winit/egui event loop thread.

**Key Functionality:**
- The round-trip to the OS notification daemon (D-Bus on Linux, toast on Windows) runs off the event-loop thread, so a slow or hung notification daemon does not affect typing latency or frame pacing
- Pending notifications queue with a capacity of 8; once full, further notifications are dropped rather than blocking
- The first drop of a saturation episode is logged (`log::warn!`); further drops in the same episode are silent until the queue drains
- On shutdown, the worker is joined with a bounded timeout so a hung notification call cannot hang application exit

---

### Category 13: CLI Argument Handling

#### Version and Help Flags

`emterm --version` prints the crate version and exits 0; `emterm --help` / `-h` prints usage text and exits 0. Both are recognized as top-level flags on the GUI and CLI-only builds.

**Key Functionality:**
- `emterm --version` prints `CARGO_PKG_VERSION` plus a newline to stdout and exits 0; runs before logger initialization and before any GUI startup — no log file, config read, or window created
- Only `args[1] == "--version"` triggers the print/exit; `--version` appearing elsewhere in the argument list (e.g. `emterm --settings --version`) is accepted but does not itself print the version
- `emterm --help` / `-h` prints usage text to stdout and exits 0; takes precedence even if an unrecognized flag appears earlier in the same invocation
- `--version` and `-h`/`--help` are listed in the Options section of `emterm --help` on both the GUI and CLI-only builds

---

#### Unknown-Flag Usage Error

An unrecognized top-level `-`-leading argument is rejected with a usage message instead of being silently ignored or misinterpreted.

**Key Functionality:**
- The first unrecognized `-`-leading argument (left-to-right) produces `emterm: unrecognized argument '<arg>'` plus usage text on stderr, exits with code 2, and creates no window
- The recognized top-level flag set is build-dependent: the GUI build recognizes `--viewer`, `--image-viewer`, `--data-viewer`, `--html-viewer` (each consumes a following value), `--settings`, `--version`, `-h`/`--help`; the CLI-only build recognizes only `--version` and `-h`/`--help`
- A value consumed by a value-taking flag (e.g. the path after `--viewer`) is never itself checked as an unknown flag
- Bare-word subcommand dispatch (`markdown`, `json`, `yaml`, `image`, `html`, `agent-status`, `mux`) happens before this classification and is unaffected

---

### Category 14: Claude Code Plugin Integration

#### eMterm Claude Code Plugin

eMterm ships a Claude Code plugin, installed via a marketplace manifest at the repository root, that reports Claude Code's lifecycle state to eMterm's agent-status mechanism and exposes eMterm's rich-display and mux-coordination CLI commands as Claude Code skills. Linux only.

**Key Functionality:**
- Installed via `/plugin marketplace add` + `/plugin install` against the eMterm repository
- Lifecycle hook reports state through Claude Code's `terminalSequence` hook-output field (an eMterm agent-status OSC 777 sequence embedded in the hook's JSON stdout); requires Claude Code v2.1.141 or later
- Hook wiring: `UserPromptSubmit`, `PostToolUse`, `PostToolUseFailure` set `working`; `Stop` sets `done`; unmatched `PermissionRequest` and a `Notification` matcher restricted to `elicitation_dialog`/`agent_needs_input` set `blocked`
- Four display skills — `display-markdown`, `display-json`, `display-yaml`, `display-image` — invoke the matching `emterm markdown|json|yaml|image` CLI subcommand on a given file (`display-image` accepts an optional `--protocol kitty|sixel` argument)
- Three mux skills — `mux-read`, `mux-send`, `mux-wait` — invoke the matching `emterm mux read|send|wait` subcommand; `--pane current` resolution delegates to the eMterm CLI via `EMTERM_PANE_ID`
- `mux-send`'s primary form for untrusted text is file redirection (`--stdin < '<file>'`) rather than inline text, keeping untrusted bytes off the command line
- Requires the `emterm`/`emterm-cli` binary installed separately for the display/mux skills; the hook script itself has no runtime prerequisite beyond POSIX `sh`

---

## Configuration

Configuration is stored in a JSON file at the platform-specific app data directory:
- Linux: `~/.local/share/net.laser5.app.emterm/settings.json`
- Windows: `%APPDATA%\net.laser5.app.emterm\settings.json`

**Key Configuration Fields:**

```json
{
  "theme": "dark",
  "color_preset": "purple",
  "font_primary": "",
  "font_secondary": "",
  "font_emoji": "",
  "font_size": 13,
  "line_height": 1.2,
  "opacity": 100,
  "cursor_shape": "block",
  "cursor_blink": true,
  "scrollbar": "auto",
  "ui_font_family": "",
  "shell": "",
  "scrollback_lines": 10000,
  "scroll_region_scrollback_enabled": true,
  "scroll_speed": 3,
  "bell": true,
  "color_scheme": "emterm",
  "middle_click_paste": true,
  "shift_enter_behavior": "alt_enter",
  "bold_brightens_ansi_colors": true,
  "notification_enabled": true,
  "tab_activity_indicator": true,
  "statusbar_enabled": false,
  "statusbar_app_line1_left": "{time}",
  "statusbar_app_line1_right": "{cwd}",
  "profiles": [],
  "ssh_connections": []
}
```

## Dependencies

### Rust Crates
| Crate | Purpose |
|-------|---------|
| `winit` | Event loop, IME, window management |
| `wgpu` | GPU surface and render pipeline |
| `egui` | In-process UI elements |
| `swash` + `zeno` + `fontdb` | Font rasterization and glyph atlas |
| `skrifa` + `tiny-skia` | COLRv1 paint-graph traversal and rasterization for color emoji |
| `wry` | Child WebView windows (Markdown viewer, settings, data viewer) |
| `portable-pty` | Cross-platform PTY abstraction |
| `vt100` | Daemon-side shadow grid for snapshot assembly |
| `vte` | Escape sequence tokenizing for daemon-side OSC 8 link tracking |
| `bincode` | IPC control message serialization |
| `serde` / `serde_json` | Settings serialization |
| `base64` | Base64 encoding for image/markdown transfer |
| `log` / `env_logger` | Logging |
| `notify-rust` | OS native desktop notifications |

### TypeScript (child WebView bundles)
| Package | Purpose |
|---------|---------|
| `marked` | Markdown parsing |
| `highlight.js` | Syntax highlighting |
| `mermaid` | Diagram rendering (lazy loaded) |
| `dompurify` | XSS sanitization |

## Technical Notes

### OSC 777 Extension Protocol

eMterm uses OSC 777 as its custom extension namespace:

```
ESC ] 777 ; emterm ; <subsystem> ; <verb> ; <params...> ST
```

Subsystems:
- `markdown` - Markdown display session (begin/chunk/end)
- `fold` - Output folding annotation
- `download` - File download session (begin/chunk/end)
- `statusbar` - Status bar content injection (set/clear/show/hide)

### Feature Gates

The `gui` feature (default-on) toggles the windowed terminal stack:

- **`gui` on** — full binary: winit + wgpu + egui terminal, wry child WebViews, mux/tabs/PTY, term_core/term_images/mux_ipc, font stack (swash/zeno/fontdb), bell/notifications/clipboard/SVG icon
- **`gui` off** (`--no-default-features`) — CLI only: just the `markdown` / `json` / `yaml` / `image` subcommands

### Build Layout

| Purpose | Target dir |
|---------|-----------|
| Quick check / unit tests | `src-tauri/target` |
| Release binary (Linux host) | `src-tauri/target-host` |
| Windows cross-build | `src-tauri/target-win` |

The GUI build (`build.rs`) auto-fetches any missing bundled font via `scripts/fetch-fonts.sh` (e.g. in a freshly created `git worktree add` checkout) before stopping the build. Setting `EMTERM_SKIP_FONT_FETCH=1` disables the automatic fetch; a missing font then stops the build with the same actionable message.

### Testing

- Rust unit + integration tests: `CARGO_TARGET_DIR=src-tauri/target cargo test --manifest-path src-tauri/Cargo.toml`
- TypeScript tests (child WebView bundles): `bun test`
- Type checking: `bun run typecheck`
- CLI-only feature check: `CARGO_TARGET_DIR=src-tauri/target cargo check --manifest-path src-tauri/Cargo.toml --no-default-features`
