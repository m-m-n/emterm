//! OSC 8 link tracking beside the daemon's shadow parser
//! (mux-alt-screen-osc8-restore).
//!
//! The vt100 grid of the shadow parser has no notion of hyperlinks, so the
//! alt-screen dump it produces drops them. [`LinkTracker`] keeps a second
//! vt100 grid of the same size whose only information is, per cell, which
//! link the cell belongs to (carried as the foreground colour), and
//! [`LinkTracker::screen_dump`] puts the matching OSC 8 sequences back into
//! the main parser's formatted contents. Only OSC 8 is added: every byte of
//! the formatted contents is kept, in order.
//!
//! The link content comes from the program running in the pane and is never
//! logged.

use std::collections::{HashMap, HashSet};
use std::io::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

/// Longest tracked link: parameters plus URI, in bytes.
pub(super) const MAX_LINK_BYTES: usize = 8 * 1024;
/// Largest annotated dump; a larger one is replaced by the plain contents.
pub(super) const MAX_ANNOTATED_DUMP_BYTES: usize = 8 * 1024 * 1024;
/// Smallest table size that triggers a sweep of unused links.
pub(super) const SWEEP_FLOOR: usize = 1024;
/// The OSC parameter count at which `vte` stops recording separators, so the
/// tail of the URI may be missing.
const MAX_OSC_PARAMS: usize = 16;
/// Link numbers are carried in a 24-bit RGB foreground colour.
const MAX_LINK_NUMBER: u32 = 0x00FF_FFFF;
const OSC8_CLOSE: &[u8] = b"\x1b]8;;\x1b\\";

/// Parameters and URI of one link.
type Link = Arc<(String, String)>;

/// Link number <-> link. The same parameters and URI share a number.
struct LinkTable {
    by_number: HashMap<u32, Link>,
    by_link: HashMap<Link, u32>,
    /// Where the search for the next free number starts.
    next: u32,
    sweep_at: usize,
}

impl LinkTable {
    fn new() -> Self {
        Self {
            by_number: HashMap::new(),
            by_link: HashMap::new(),
            next: 1,
            sweep_at: SWEEP_FLOOR,
        }
    }

    /// Numbers are handed out in a cycle, so a removed one returns only
    /// after the cycle wraps: a cell erased under the removed link keeps its
    /// colour. `None` when every number is in use.
    fn insert(&mut self, link: Link) -> Option<u32> {
        if self.by_number.len() >= MAX_LINK_NUMBER as usize {
            return None;
        }
        let number = loop {
            let number = self.next;
            self.next = number % MAX_LINK_NUMBER + 1;
            if !self.by_number.contains_key(&number) {
                break number;
            }
        };
        self.by_number.insert(number, link.clone());
        self.by_link.insert(link, number);
        Some(number)
    }

    /// Drop every entry whose number is not in `live`, and set the size of
    /// the next sweep to twice what is left.
    fn sweep(&mut self, live: &HashSet<u32>) {
        let by_link = &mut self.by_link;
        self.by_number.retain(|number, link| {
            let keep = live.contains(number);
            if !keep {
                by_link.remove(link);
            }
            keep
        });
        self.sweep_at = SWEEP_FLOOR.max(2 * self.by_number.len());
    }
}

/// The link number a cell of the link grid carries.
fn cell_link(screen: &vt100::Screen, row: u16, col: u16) -> Option<u32> {
    let cell = screen.cell(row, col)?;
    match cell.fgcolor() {
        vt100::Color::Rgb(r, g, b) if cell.has_contents() => Some(u32::from_be_bytes([0, r, g, b])),
        _ => None,
    }
}

/// Everything the tokenizer's callbacks act on.
struct LinkState {
    /// Same size as the main grid. Receives what is shown on the alternate
    /// screen (without SGR), the screen switches and RIS.
    grid: vt100::Parser,
    /// Bytes for `grid` not yet processed. Always whole sequences.
    pending: Vec<u8>,
    /// The link the pane has open.
    current: Option<u32>,
    table: LinkTable,
    /// Whether `grid` corresponds to the main grid.
    in_step: bool,
    /// Whether the pane has ever opened a tracked link.
    ever_linked: bool,
    /// The string being tokenized holds a control character: a C0 byte the
    /// tokenizer discarded, or the CAN or SUB that cuts it short.
    swallowed_control: bool,
    /// The current chunk passed something to `grid`, so it may have freed a
    /// link.
    fed_grid: bool,
    /// Set by the `execute` callback.
    executed: bool,
    /// Sweeps run so far.
    #[cfg(test)]
    sweeps: usize,
}

impl LinkState {
    fn new(rows: u16, cols: u16) -> Self {
        Self {
            grid: vt100::Parser::new(rows, cols, 0),
            pending: Vec::new(),
            current: None,
            table: LinkTable::new(),
            in_step: true,
            ever_linked: false,
            swallowed_control: false,
            fed_grid: false,
            executed: false,
            #[cfg(test)]
            sweeps: 0,
        }
    }

    fn flush(&mut self) {
        if !self.pending.is_empty() {
            self.grid.process(&self.pending);
            self.pending.clear();
            self.fed_grid = true;
        }
    }

    fn on_alternate_screen(&self) -> bool {
        // Up to date: the only sequences that switch screens are flushed
        // as soon as they are queued.
        self.grid.screen().alternate_screen()
    }

    /// Make the grid's foreground colour encode the current link.
    fn set_colour(&mut self) {
        match self.current {
            Some(number) => {
                let [_, r, g, b] = number.to_be_bytes();
                // Writing into a `Vec` cannot fail.
                let _ = write!(self.pending, "\x1b[38;2;{r};{g};{b}m");
            }
            None => self.pending.extend_from_slice(b"\x1b[39m"),
        }
    }

    /// The number of the link `params` / `uri`, or `None` when it is not
    /// tracked.
    fn number_of(&mut self, params: &[u8], uri: &[u8]) -> Option<u32> {
        if params.len() + uri.len() > MAX_LINK_BYTES {
            return None;
        }
        let params = std::str::from_utf8(params).ok()?;
        let uri = std::str::from_utf8(uri).ok()?;
        if params.chars().chain(uri.chars()).any(char::is_control) {
            return None;
        }
        let link: Link = Arc::new((params.to_owned(), uri.to_owned()));
        if let Some(&number) = self.table.by_link.get(&link) {
            return Some(number);
        }
        if self.table.by_number.len() >= self.table.sweep_at {
            self.sweep();
        }
        self.table.insert(link)
    }

    /// Sweep if there is anything to remove from.
    fn sweep_tracked(&mut self) {
        if !self.table.by_number.is_empty() {
            self.sweep();
        }
    }

    /// Remove the links that neither the grid nor the current link refer to.
    fn sweep(&mut self) {
        #[cfg(test)]
        {
            self.sweeps += 1;
        }
        self.flush();
        // Only the alternate grid ever holds characters. While the main
        // screen is shown, switch to it and back to read it (mode 47 keeps
        // both grids and cursors as they are).
        let on_main = !self.on_alternate_screen();
        if on_main {
            self.grid.process(b"\x1b[?47h");
        }
        let screen = self.grid.screen();
        let (rows, cols) = screen.size();
        let mut live: HashSet<u32> = self.current.into_iter().collect();
        for row in 0..rows {
            live.extend((0..cols).filter_map(|col| cell_link(screen, row, col)));
        }
        if on_main {
            self.grid.process(b"\x1b[?47l");
        }
        self.table.sweep(&live);
    }
}

impl vte::Perform for LinkState {
    fn print(&mut self, c: char) {
        if self.on_alternate_screen() {
            let mut utf8 = [0; 4];
            self.pending
                .extend_from_slice(c.encode_utf8(&mut utf8).as_bytes());
        }
    }

    fn execute(&mut self, byte: u8) {
        self.executed = true;
        // A C1 control has no single-byte UTF-8 form, and the main parser
        // does nothing with it.
        if byte.is_ascii() && self.on_alternate_screen() {
            self.pending.push(byte);
        }
    }

    fn esc_dispatch(&mut self, intermediates: &[u8], _ignore: bool, byte: u8) {
        if intermediates.is_empty() && byte == b'c' {
            self.pending.extend_from_slice(b"\x1bc");
            self.flush();
            self.in_step = true;
            self.set_colour();
        } else if self.on_alternate_screen() {
            self.pending.push(0x1b);
            self.pending.extend_from_slice(intermediates);
            self.pending.push(byte);
            if intermediates.is_empty() && byte == b'8' {
                self.set_colour();
            }
        }
    }

    fn csi_dispatch(
        &mut self,
        params: &vte::Params,
        intermediates: &[u8],
        _ignore: bool,
        action: char,
    ) {
        let mode_switch = intermediates.first() == Some(&b'?') && matches!(action, 'h' | 'l');
        let sgr = intermediates.is_empty() && action == 'm';
        if !mode_switch && (sgr || !self.on_alternate_screen()) {
            return;
        }
        // Private markers go before the parameters, intermediates after.
        let is_marker = |byte: &u8| (0x3c..=0x3f).contains(byte);
        self.pending.extend_from_slice(b"\x1b[");
        self.pending
            .extend(intermediates.iter().copied().filter(is_marker));
        for (i, param) in params.iter().enumerate() {
            if i > 0 {
                self.pending.push(b';');
            }
            for (j, sub) in param.iter().enumerate() {
                if j > 0 {
                    self.pending.push(b':');
                }
                let _ = write!(self.pending, "{sub}");
            }
        }
        self.pending
            .extend(intermediates.iter().copied().filter(|b| !is_marker(b)));
        // A final byte is ASCII.
        self.pending.push(action as u8);
        if mode_switch {
            self.flush();
            if action == 'h' && params.iter().any(|p| p == [1049]) {
                self.in_step = true;
            }
            self.set_colour();
        }
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], _bell_terminated: bool) {
        let tainted = std::mem::take(&mut self.swallowed_control);
        // The client reads the OSC number numerically, so leading zeros
        // count as OSC 8 too.
        let is_osc8 = |number: &[u8]| {
            number.ends_with(b"8") && number[..number.len() - 1].iter().all(|&b| b == b'0')
        };
        if params.len() < 3 || !is_osc8(params[0]) {
            return;
        }
        self.current = None;
        if !tainted && params.len() < MAX_OSC_PARAMS {
            let uri = params[2..].join(&b';');
            if !uri.is_empty() {
                self.current = self.number_of(params[1], &uri);
                self.ever_linked |= self.current.is_some();
            }
        }
        self.set_colour();
    }
}

/// The link half of the shadow parser.
pub(super) struct LinkTracker {
    tokenizer: vte::Parser,
    state: LinkState,
    rows: u16,
    cols: u16,
    #[cfg(test)]
    panic_on_next_process: bool,
}

impl LinkTracker {
    pub(super) fn new(rows: u16, cols: u16) -> Self {
        Self {
            tokenizer: vte::Parser::new(),
            state: LinkState::new(rows, cols),
            rows,
            cols,
            #[cfg(test)]
            panic_on_next_process: false,
        }
    }

    /// Follow one chunk of pane output. A panic stays inside the tracker.
    pub(super) fn process(&mut self, bytes: &[u8]) {
        if catch_unwind(AssertUnwindSafe(|| self.advance(bytes))).is_err() {
            self.recover();
        }
    }

    pub(super) fn resize(&mut self, rows: u16, cols: u16) {
        self.rows = rows;
        self.cols = cols;
        let state = &mut self.state;
        let resized = catch_unwind(AssertUnwindSafe(|| {
            state.grid.screen_mut().set_size(rows, cols);
            state.sweep_tracked();
        }));
        if resized.is_err() {
            self.recover();
        }
    }

    /// Start over with an empty grid that is out of step until the next
    /// mode 1049 switch or RIS.
    fn recover(&mut self) {
        self.tokenizer = vte::Parser::new();
        self.state.grid = vt100::Parser::new(self.rows, self.cols, 0);
        self.state.pending.clear();
        // The rest of the chunk was not read, so the open link is unknown.
        self.state.current = None;
        // The grid is new, so no cell refers to any link.
        self.state.table = LinkTable::new();
        self.state.swallowed_control = false;
        self.state.in_step = false;
        log::warn!("shadow link tracker panicked; dumps carry no links until the screen restarts");
    }

    fn advance(&mut self, bytes: &[u8]) {
        #[cfg(test)]
        if std::mem::take(&mut self.panic_on_next_process) {
            panic!("injected link tracker panic");
        }
        self.state.fed_grid = false;
        // `vte` silently drops most C0 bytes inside an OSC string, which
        // would turn a link with a control character into a different link.
        // Such a byte is fed on its own: one that reaches no `execute`
        // callback was swallowed. CAN and SUB make `vte` report the OSC
        // before the byte itself, so the OSC is marked before they are fed.
        let mut start = 0;
        for (i, &byte) in bytes.iter().enumerate() {
            match byte {
                0x1b => {
                    self.tokenizer.advance(&mut self.state, &bytes[start..=i]);
                    self.state.swallowed_control = false;
                    start = i + 1;
                }
                0x18 | 0x1a => {
                    self.tokenizer.advance(&mut self.state, &bytes[start..i]);
                    self.state.swallowed_control = true;
                    self.tokenizer.advance(&mut self.state, &bytes[i..=i]);
                    // No OSC is open any more.
                    self.state.swallowed_control = false;
                    start = i + 1;
                }
                0x00..=0x1f if byte != 0x07 => {
                    self.tokenizer.advance(&mut self.state, &bytes[start..i]);
                    self.state.executed = false;
                    self.tokenizer.advance(&mut self.state, &bytes[i..=i]);
                    self.state.swallowed_control |= !self.state.executed;
                    start = i + 1;
                }
                _ => {}
            }
        }
        self.tokenizer.advance(&mut self.state, &bytes[start..]);
        self.state.flush();
        if self.state.fed_grid {
            self.state.sweep_tracked();
        }
    }

    /// The dump of `screen`, the main parser's screen: its formatted
    /// contents, with the OSC 8 links of the pane when it shows the
    /// alternate screen.
    pub(super) fn screen_dump(&self, screen: &vt100::Screen) -> Vec<u8> {
        let plain = screen.contents_formatted();
        let grid = self.state.grid.screen();
        if !screen.alternate_screen()
            || !self.state.ever_linked
            || !self.state.in_step
            || !grid.alternate_screen()
            || grid.size() != screen.size()
        {
            return plain;
        }
        match catch_unwind(AssertUnwindSafe(|| self.annotate(&plain))) {
            Ok(Some(annotated)) => annotated,
            Ok(None) | Err(_) => plain,
        }
    }

    /// `plain` with OSC 8 added: closed at the start, changed directly before
    /// each character whose cell has another link, and left as the pane has
    /// it at the end. `None` when the result is over the size limit.
    fn annotate(&self, plain: &[u8]) -> Option<Vec<u8>> {
        let grid = self.state.grid.screen();
        let (rows, cols) = grid.size();
        // Replays `plain` to learn which cell each character lands in.
        let mut scratch = vt100::Parser::new(rows, cols, 0);
        let mut tokenizer = vte::Parser::new();
        let mut printed = Printed(None);
        let mut out = OSC8_CLOSE.to_vec();
        let mut open = None;
        let (mut copied, mut replayed) = (0, 0);
        for end in 1..=plain.len() {
            tokenizer.advance(&mut printed, &plain[end - 1..end]);
            let Some(c) = printed.0.take() else {
                continue;
            };
            let start = end - c.len_utf8();
            scratch.process(&plain[replayed..start]);
            let before = scratch.screen().cursor_position();
            scratch.process(&plain[start..end]);
            replayed = end;
            let (row, col) = scratch.screen().cursor_position();
            // A zero-width character leaves the cursor where it was.
            if col == 0 || (cols > 1 && before == (row, col)) {
                continue;
            }
            // The link of a wide character is that of its lead cell.
            let wide = col >= 2
                && scratch
                    .screen()
                    .cell(row, col - 1)
                    .is_some_and(vt100::Cell::is_wide_continuation);
            let lead = if wide { col - 2 } else { col - 1 };
            let link = cell_link(grid, row, lead)
                .filter(|number| self.state.table.by_number.contains_key(number));
            if link != open {
                out.extend_from_slice(&plain[copied..start]);
                copied = start;
                self.write_link(&mut out, link);
                open = link;
                if out.len() > MAX_ANNOTATED_DUMP_BYTES {
                    return None;
                }
            }
        }
        out.extend_from_slice(&plain[copied..]);
        self.write_link(&mut out, self.state.current);
        (out.len() <= MAX_ANNOTATED_DUMP_BYTES).then_some(out)
    }

    /// Append the OSC 8 that opens `link`, or closes the open one.
    fn write_link(&self, out: &mut Vec<u8>, link: Option<u32>) {
        match link.and_then(|number| self.state.table.by_number.get(&number)) {
            Some(link) => {
                let (params, uri) = &**link;
                let _ = write!(out, "\x1b]8;{params};{uri}\x1b\\");
            }
            None => out.extend_from_slice(OSC8_CLOSE),
        }
    }

    #[cfg(test)]
    pub(super) fn inject_panic(&mut self) {
        self.panic_on_next_process = true;
    }

    #[cfg(test)]
    pub(super) fn link_count(&self) -> usize {
        self.state.table.by_number.len()
    }
}

/// The character the last tokenizer step printed.
struct Printed(Option<char>);

impl vte::Perform for Printed {
    fn print(&mut self, c: char) {
        self.0 = Some(c);
    }
}

/// Link assertions shared by the tracker tests and the four restore-route
/// tests: `term_core` is the oracle for what a replayed dump links.
#[cfg(test)]
pub(in crate::mux) mod oracle {
    use term_core::terminal_core::TerminalCore;

    pub(in crate::mux) const COLS: u16 = 80;
    pub(in crate::mux) const ROWS: u16 = 24;

    /// An alternate screen with two links (one carrying an `id` parameter)
    /// and unlinked text between them.
    pub(in crate::mux) const ROUTE_FIXTURE: &[u8] = b"\x1b[?1049h\
\x1b[2;3H\x1b]8;id=a;https://example.com/a\x1b\\LINK\x1b]8;;\x1b\\ plain\
\x1b[4;1H\x1b]8;;https://example.com/b;v=1\x07two\x1b]8;;\x07";

    /// `(row, col, params, uri)` of one linked cell.
    pub(in crate::mux) type LinkedCell = (u16, u16, String, String);

    /// Every linked cell of the core's viewport, in row / column order.
    pub(in crate::mux) fn linked_cells(
        core: &TerminalCore,
        cols: u16,
        rows: u16,
    ) -> Vec<LinkedCell> {
        let mut cells = Vec::new();
        for row in 0..rows {
            for col in 0..cols {
                let id = core.get_cell_hyperlink_id(col, row);
                if id != 0 {
                    cells.push((
                        row,
                        col,
                        core.get_hyperlink_params(id),
                        core.get_hyperlink_uri(id),
                    ));
                }
            }
        }
        cells
    }

    /// The linked cells [`ROUTE_FIXTURE`] leaves on screen.
    pub(in crate::mux) fn route_fixture_cells() -> Vec<LinkedCell> {
        let a = (2..6).map(|col| (1, col, "id=a".into(), "https://example.com/a".into()));
        let b = (0..3).map(|col| (3, col, String::new(), "https://example.com/b;v=1".into()));
        a.chain(b).collect()
    }

    /// Replay an encoded `Snapshot` wire payload into a fresh core and
    /// return its linked cells.
    pub(in crate::mux) fn linked_cells_of_payload(payload: &[u8]) -> Vec<LinkedCell> {
        let (segments, content) = mux_ipc::protocol::decode_snapshot_payload(payload);
        let segments: Vec<term_core::terminal_core::ReplaySegment> = segments
            .iter()
            .map(|s| term_core::terminal_core::ReplaySegment {
                offset: s.offset,
                cols: s.cols,
                rows: s.rows,
            })
            .collect();
        let mut core = TerminalCore::new(COLS, ROWS, 1000);
        core.reset_and_replay_segments(content, &segments);
        linked_cells(&core, COLS, ROWS)
    }

    /// An alternate screen with every restored input mode enabled.
    pub(in crate::mux) const INPUT_MODE_FIXTURE: &[u8] =
        b"\x1b[?1049h\x1b[?1003h\x1b[?1006h\x1b[?1h\x1b=\x1b[?2004hTUI";

    /// An alternate screen without input modes.
    pub(in crate::mux) const NO_INPUT_MODE_FIXTURE: &[u8] = b"\x1b[?1049hPLAIN";

    /// The input modes a client has after a replay.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub(in crate::mux) struct InputModes {
        pub mouse_normal: bool,
        pub mouse_button: bool,
        pub mouse_any: bool,
        pub mouse_sgr: bool,
        pub bracketed_paste: bool,
        pub application_cursor: bool,
        pub application_keypad: bool,
    }

    /// What [`INPUT_MODE_FIXTURE`] enables.
    pub(in crate::mux) const FIXTURE_INPUT_MODES: InputModes = InputModes {
        mouse_normal: false,
        mouse_button: false,
        mouse_any: true,
        mouse_sgr: true,
        bracketed_paste: true,
        application_cursor: true,
        application_keypad: true,
    };

    /// A client that replays successive snapshots into one core. The mode
    /// bits of `term_core` are the oracle. It has no bit for the application
    /// cursor, which it reports to the host as a mode action, and it does not
    /// handle the application keypad at all, so a vt100 parser fed the same
    /// bytes answers for that one. The application cursor is kept here between
    /// replays, as a host does.
    pub(in crate::mux) struct ModeClient {
        core: TerminalCore,
        keypad: vt100::Parser,
        application_cursor: bool,
    }

    impl ModeClient {
        pub(in crate::mux) fn new() -> Self {
            Self {
                core: TerminalCore::new(COLS, ROWS, 1000),
                keypad: vt100::Parser::new(ROWS, COLS, 0),
                application_cursor: false,
            }
        }

        /// Replay an encoded `Snapshot` wire payload and return the modes.
        pub(in crate::mux) fn replay(&mut self, payload: &[u8]) -> InputModes {
            use term_core::terminal_core::{
                MODE_BRACKETED_PASTE, MODE_MOUSE_ANY_EVENT_TRACKING,
                MODE_MOUSE_BUTTON_EVENT_TRACKING, MODE_MOUSE_NORMAL_TRACKING,
                MODE_MOUSE_SGR_ENCODING,
            };

            let (segments, content) = mux_ipc::protocol::decode_snapshot_payload(payload);
            let segments: Vec<term_core::terminal_core::ReplaySegment> = segments
                .iter()
                .map(|s| term_core::terminal_core::ReplaySegment {
                    offset: s.offset,
                    cols: s.cols,
                    rows: s.rows,
                })
                .collect();
            let actions = self.core.reset_and_replay_segments(content, &segments);
            self.keypad.process(content);
            if let Some(enabled) = application_cursor_action(&actions) {
                self.application_cursor = enabled;
            }
            InputModes {
                mouse_normal: self.core.get_mode(MODE_MOUSE_NORMAL_TRACKING),
                mouse_button: self.core.get_mode(MODE_MOUSE_BUTTON_EVENT_TRACKING),
                mouse_any: self.core.get_mode(MODE_MOUSE_ANY_EVENT_TRACKING),
                mouse_sgr: self.core.get_mode(MODE_MOUSE_SGR_ENCODING),
                bracketed_paste: self.core.get_mode(MODE_BRACKETED_PASTE),
                application_cursor: self.application_cursor,
                application_keypad: self.keypad.screen().application_keypad(),
            }
        }
    }

    /// Whether the last DECCKM mode action of a replay is a set, or `None`
    /// when the replay holds none. A mode action is one byte, or three for
    /// `0xFF` (set) / `0xFE` (reset) + mode number.
    fn application_cursor_action(actions: &[u8]) -> Option<bool> {
        let mut enabled = None;
        let mut rest = actions;
        while let Some((&code, tail)) = rest.split_first() {
            rest = tail;
            if code == 0xFF || code == 0xFE {
                if tail.starts_with(&[1, 0]) {
                    enabled = Some(code == 0xFF);
                }
                rest = tail.get(2..).unwrap_or_default();
            }
        }
        enabled
    }
}

#[cfg(test)]
mod tests;
