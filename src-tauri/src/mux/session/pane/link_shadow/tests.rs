use super::oracle::{self, LinkedCell};
use super::*;
use crate::mux::session::pane::{ShadowParser, new_shadow_parser};
use term_core::terminal_core::TerminalCore;

const OPEN_A: &str = "\x1b]8;id=a;https://example.com/a\x1b\\";
const OPEN_B: &str = "\x1b]8;;https://example.com/b\x1b\\";
const CLOSE: &str = "\x1b]8;;\x1b\\";
const ALT: &str = "\x1b[?1049h";

fn parser(cols: u16, rows: u16, input: &[u8]) -> ShadowParser {
    let mut parser = new_shadow_parser(rows, cols);
    parser.process(input);
    parser
}

fn plain(parser: &ShadowParser) -> Vec<u8> {
    parser.screen().contents_formatted()
}

/// A client core that restored `dump` onto its alternate screen.
fn restored(cols: u16, rows: u16, dump: &[u8]) -> TerminalCore {
    let mut core = TerminalCore::new(cols, rows, 100);
    core.process_pty_data_fully(ALT.as_bytes());
    core.process_pty_data_fully(dump);
    core
}

fn original(cols: u16, rows: u16, input: &[u8]) -> TerminalCore {
    let mut core = TerminalCore::new(cols, rows, 100);
    core.process_pty_data_fully(input);
    core
}

fn dump_cells(parser: &ShadowParser) -> Vec<LinkedCell> {
    let (rows, cols) = parser.screen().size();
    oracle::linked_cells(&restored(cols, rows, &parser.screen_dump()), cols, rows)
}

fn cell(row: u16, col: u16, uri: &str) -> LinkedCell {
    let params = if uri == "a" { "id=a" } else { "" };
    (
        row,
        col,
        params.into(),
        format!("https://example.com/{uri}"),
    )
}

/// `dump` with every `ESC ] 8 ; … ESC \` removed.
fn without_osc8(dump: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < dump.len() {
        if dump[i..].starts_with(b"\x1b]8;") {
            let end = dump[i..]
                .windows(2)
                .position(|w| w == b"\x1b\\")
                .expect("terminated OSC 8");
            i += end + 2;
        } else {
            out.push(dump[i]);
            i += 1;
        }
    }
    out
}

fn has_osc8(dump: &[u8]) -> bool {
    dump.windows(4).any(|w| w == b"\x1b]8;")
}

// ── AC-2 ───────────────────────────────────────────────────────────────────

#[test]
fn ac2_removing_osc8_gives_the_formatted_contents_byte_for_byte() {
    let screens = [
        format!(
            "{ALT}\x1b[1;31m{OPEN_A}red\x1b[0m plain\x1b[3;4H\x1b[44;4m{OPEN_B}blue\x1b[0m{CLOSE}"
        ),
        format!("{ALT}{OPEN_A}あい漢{CLOSE}x\x1b[2;1He\u{301}{OPEN_B}e\u{301}"),
        // Pending wrap at the last column, link still open.
        format!("{ALT}\x1b[2;7H{OPEN_A}abcd"),
        // Pending wrap on the bottom row, wide character.
        format!("{ALT}\x1b[4;9H{OPEN_A}漢{CLOSE}"),
        // Wrapped rows, then the cursor elsewhere.
        format!("{ALT}{OPEN_B}0123456789abc{CLOSE}def\x1b[1;5H"),
        format!("{ALT}{OPEN_B}x{CLOSE}\x1b[3;3H"),
        format!("{ALT}{OPEN_B}012345678{CLOSE}\x1b[K\x1b[2;1H\x1b[41m\x1b[K\x1b[3;2Hz"),
    ];
    for input in screens {
        let parser = parser(10, 4, input.as_bytes());
        let dump = parser.screen_dump();
        assert!(has_osc8(&dump), "premise: annotated: {input:?}");
        assert_eq!(without_osc8(&dump), plain(&parser), "{input:?}");
        assert_eq!(
            dump_cells(&parser),
            oracle::linked_cells(&original(10, 4, input.as_bytes()), 10, 4),
            "{input:?}"
        );
    }
}

#[test]
fn ac2_a_pane_without_osc8_dumps_the_formatted_contents() {
    let parser = parser(10, 4, format!("{ALT}\x1b[32mhello\x1b[3;3Hあ").as_bytes());
    assert_eq!(parser.screen_dump(), plain(&parser));
}

#[test]
fn ac2_the_main_screen_dump_is_the_formatted_contents() {
    let parser = parser(10, 4, format!("{OPEN_A}main{CLOSE}").as_bytes());
    assert_eq!(parser.screen_dump(), plain(&parser));
}

// ── AC-3 ───────────────────────────────────────────────────────────────────

/// Outputs that exercise the FR5 operations on an 8x4 screen.
fn operations() -> Vec<(&'static str, String)> {
    let link = format!("{ALT}{OPEN_A}abcd{CLOSE}ef\r\n{OPEN_B}ghij{CLOSE}");
    [
        ("wrap", format!("{ALT}{OPEN_A}0123456789{CLOSE}xy")),
        ("scroll", format!("{link}\r\n\n\n")),
        (
            "scroll region",
            format!("{link}\x1b[1;3r\x1b[3;1H\n{OPEN_A}s"),
        ),
        ("reverse index", format!("{link}\x1b[1;1H\x1bM")),
        ("insert line", format!("{link}\x1b[1;1H\x1b[L")),
        ("delete line", format!("{link}\x1b[1;1H\x1b[M")),
        ("scroll up down", format!("{link}\x1b[S\x1b[2T")),
        ("insert chars", format!("{link}\x1b[1;2H\x1b[2@")),
        ("delete chars", format!("{link}\x1b[1;2H\x1b[2P")),
        ("erase chars", format!("{link}\x1b[1;2H\x1b[2X")),
        ("erase line", format!("{link}\x1b[1;3H\x1b[K")),
        ("erase display", format!("{link}\x1b[2;2H\x1b[1J")),
        ("overwrite", format!("{link}\x1b[1;2HZ{OPEN_B}Y")),
        ("wide", format!("{ALT}{OPEN_A}漢字{CLOSE}a{OPEN_B}漢")),
        (
            "save restore",
            format!("{ALT}{OPEN_A}ab\x1b7\x1b[31m{CLOSE}\x1b[3;1Hc\x1b8d{OPEN_B}e"),
        ),
        ("ris", format!("{link}{OPEN_A}\x1bc{ALT}after{CLOSE}")),
        (
            "1049 round trip",
            format!("{link}\x1b[?1049lmain\x1b[?1049h\x1b[2J\x1b[H{OPEN_B}n"),
        ),
        (
            "47 re-entry",
            format!("\x1b[?47h{OPEN_A}ab\x1b[?47l{CLOSE}main\x1b[?47hcd"),
        ),
        (
            "47 open on main",
            format!("\x1b[?47h{OPEN_A}ab\x1b[?47l{OPEN_B}\x1b[?47hcd"),
        ),
        (
            "sgr",
            format!("{ALT}{OPEN_A}a\x1b[38;5;9mb\x1b[0mc\x1b[38;2;0;0;1md\x1b[39me"),
        ),
    ]
    .into_iter()
    .collect()
}

#[test]
fn ac3_cell_links_stay_correct_across_the_operations() {
    for (name, input) in operations() {
        let parser = parser(8, 4, input.as_bytes());
        let dump = parser.screen_dump();
        assert_eq!(without_osc8(&dump), plain(&parser), "{name}");
        assert_eq!(
            dump_cells(&parser),
            oracle::linked_cells(&original(8, 4, input.as_bytes()), 8, 4),
            "{name}"
        );
    }
}

/// The 47 form re-enters a grid that was left with its links; the link was
/// closed on the main screen, so the new characters have none.
#[test]
fn ac3_mode_47_re_entry_keeps_the_links_of_the_retained_grid() {
    let input = format!("\x1b[?47h{OPEN_A}ab\x1b[?47l{CLOSE}main\x1b[?47hcd");
    let parser = parser(8, 4, input.as_bytes());
    assert_eq!(dump_cells(&parser), vec![cell(0, 0, "a"), cell(0, 1, "a")]);
}

/// Entering through mode 1049 starts from an empty grid on the daemon, so
/// only what follows is linked.
#[test]
fn ac3_mode_1049_re_entry_starts_from_an_empty_grid() {
    let input = format!("{ALT}{OPEN_A}abcd{CLOSE}\x1b[?1049lmain{ALT}{OPEN_B}n");
    let parser = parser(8, 4, input.as_bytes());
    assert_eq!(dump_cells(&parser), vec![cell(0, 0, "b")]);
}

#[test]
fn ac3_cell_links_follow_a_resize() {
    let mut parser = parser(8, 4, format!("{ALT}{OPEN_A}abcdef{CLOSE}").as_bytes());
    parser.resize(3, 4);
    assert_eq!(
        dump_cells(&parser),
        (0..4).map(|col| cell(0, col, "a")).collect::<Vec<_>>()
    );
    parser.resize(5, 10);
    parser.process(format!("\x1b[5;9H{OPEN_B}z").as_bytes());
    let mut expected: Vec<_> = (0..4).map(|col| cell(0, col, "a")).collect();
    expected.push(cell(4, 8, "b"));
    assert_eq!(dump_cells(&parser), expected);
}

#[test]
fn ac3_a_split_at_any_byte_position_gives_the_same_dump() {
    for (name, input) in operations() {
        let bytes = input.as_bytes();
        let whole = parser(8, 4, bytes).screen_dump();
        assert!(has_osc8(&whole), "premise: annotated: {name}");
        for at in 1..bytes.len() {
            let mut split = parser(8, 4, &bytes[..at]);
            split.process(&bytes[at..]);
            assert_eq!(split.screen_dump(), whole, "{name} split at {at}");
        }
    }
}

// ── AC-4 ───────────────────────────────────────────────────────────────────

#[test]
fn ac4_a_character_after_the_restore_has_the_original_link_state() {
    for (name, input) in [
        ("open", format!("{ALT}{OPEN_A}ab")),
        ("closed", format!("{ALT}{OPEN_A}ab{CLOSE}")),
        (
            "open, cursor on unlinked text",
            format!("{ALT}xyz{OPEN_A}ab\x1b[1;2H"),
        ),
        (
            "closed, cursor after linked text",
            format!("{ALT}{OPEN_A}ab{CLOSE}\x1b[3;1Hc\x1b[1;3H"),
        ),
    ] {
        let parser = parser(8, 4, input.as_bytes());
        let mut client = restored(8, 4, &parser.screen_dump());
        let mut source = original(8, 4, input.as_bytes());
        client.process_pty_data_fully(b"Q");
        source.process_pty_data_fully(b"Q");
        assert_eq!(
            oracle::linked_cells(&client, 8, 4),
            oracle::linked_cells(&source, 8, 4),
            "{name}"
        );
    }
}

// ── AC-5 ───────────────────────────────────────────────────────────────────

mod warnings {
    use std::cell::RefCell;
    use std::sync::Once;

    thread_local! {
        static CAPTURED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    struct Capture;

    impl log::Log for Capture {
        fn enabled(&self, metadata: &log::Metadata) -> bool {
            metadata.level() <= log::Level::Warn
        }
        fn log(&self, record: &log::Record) {
            if self.enabled(record.metadata()) {
                CAPTURED.with(|c| c.borrow_mut().push(record.args().to_string()));
            }
        }
        fn flush(&self) {}
    }

    /// The warnings `run` logs on this thread.
    pub(super) fn during(run: impl FnOnce()) -> Vec<String> {
        static INSTALL: Once = Once::new();
        INSTALL.call_once(|| {
            log::set_logger(&Capture).expect("no other test logger");
            log::set_max_level(log::LevelFilter::Warn);
        });
        CAPTURED.with(|c| c.borrow_mut().clear());
        run();
        CAPTURED.with(|c| c.borrow_mut().split_off(0))
    }
}

#[test]
fn ac5_a_tracker_panic_leaves_the_main_parser_correct_and_the_dump_plain() {
    let mut parser = parser(20, 4, format!("{ALT}{OPEN_A}ab").as_bytes());
    parser.inject_tracker_panic();

    let logged = warnings::during(|| {
        parser.process(format!("cd\x1b]2;title\x07\x1b[2;3H{OPEN_B}ef").as_bytes());
    });

    assert_eq!(logged.len(), 1, "one warning: {logged:?}");
    assert!(!logged[0].contains("example.com"), "{logged:?}");
    assert_eq!(parser.take_title().as_deref(), Some("title"));
    assert_eq!(parser.screen().contents(), "abcd\n  ef");
    assert_eq!(parser.screen().cursor_position(), (1, 4));
    assert_eq!(parser.screen_dump(), plain(&parser));
}

#[test]
fn ac5_links_come_back_after_mode_1049_or_ris_but_not_mode_47() {
    for (restart, restores) in [
        ("\x1b[?1049h", true),
        ("\x1bc\x1b[?47h", true),
        ("\x1b[?47h", false),
    ] {
        let mut parser = parser(20, 4, ALT.as_bytes());
        parser.inject_tracker_panic();
        parser.process(b"lost");

        parser.process(format!("{restart}{OPEN_A}k{CLOSE}").as_bytes());

        assert_eq!(has_osc8(&parser.screen_dump()), restores, "{restart:?}");
        if restores {
            assert_eq!(dump_cells(&parser).len(), 1, "{restart:?}");
        }
    }
}

// ── AC-6 ───────────────────────────────────────────────────────────────────

#[test]
fn ac6_an_excluded_link_is_not_tracked_and_closes_the_open_one() {
    let long = format!("\x1b]8;;https://x/{}\x1b\\", "u".repeat(MAX_LINK_BYTES));
    let many = format!("\x1b]8;;https://x/{}\x1b\\", ";p".repeat(20));
    let excluded: [(&str, Vec<u8>); 7] = [
        ("over 8 KiB", long.into_bytes()),
        ("DEL", b"\x1b]8;;https://x/\x7f\x1b\\".to_vec()),
        ("C1", "\x1b]8;;https://x/\u{85}\x1b\\".as_bytes().to_vec()),
        ("tab", b"\x1b]8;;https://x/\ty\x1b\\".to_vec()),
        (
            "control in parameters",
            b"\x1b]8;id=\x01;https://x/\x07".to_vec(),
        ),
        ("not UTF-8", b"\x1b]8;;https://x/\xff\x1b\\".to_vec()),
        ("item maximum", many.into_bytes()),
    ];
    for (name, link) in excluded {
        let mut parser = parser(20, 4, format!("{ALT}{OPEN_A}a").as_bytes());
        parser.process(&link);
        parser.process(b"z");
        assert_eq!(dump_cells(&parser), vec![cell(0, 0, "a")], "{name}");
        let dump = parser.screen_dump();
        assert!(!dump.windows(10).any(|w| w == b"https://x/"), "{name}");
    }
}

#[test]
fn ac6_a_link_of_exactly_8_kib_is_tracked() {
    let uri = "u".repeat(MAX_LINK_BYTES);
    let parser = parser(20, 4, format!("{ALT}\x1b]8;;{uri}\x1b\\a").as_bytes());
    assert_eq!(dump_cells(&parser), vec![(0, 0, String::new(), uri)]);
}

#[test]
fn ac6_an_annotated_dump_over_8_mib_is_replaced_by_the_plain_contents() {
    assert_eq!(MAX_ANNOTATED_DUMP_BYTES, 8 * 1024 * 1024);
    // Alternating links of nearly 8 KiB: one OSC 8 per cell.
    let open = |name: char| format!("\x1b]8;;{}\x1b\\", name.to_string().repeat(8000));
    let pair = format!("{}x{}y", open('a'), open('b'));
    let under = parser(80, 24, format!("{ALT}{}", pair.repeat(500)).as_bytes());
    assert!(has_osc8(&under.screen_dump()));
    let over = parser(80, 24, format!("{ALT}{}", pair.repeat(540)).as_bytes());
    assert_eq!(over.screen_dump(), plain(&over));
}

#[test]
fn ac6_links_that_no_cell_refers_to_leave_the_table() {
    let mut parser = parser(20, 4, ALT.as_bytes());
    parser.process(format!("\x1b[2;1H{OPEN_A}kept{CLOSE}").as_bytes());
    for i in 0..3000 {
        parser.process(format!("\x1b[1;1H\x1b]8;;https://example.com/{i}\x1b\\x").as_bytes());
    }
    assert!(parser.tracked_link_count() <= SWEEP_FLOOR);
    let mut expected = vec![cell(0, 0, "2999")];
    expected.extend((0..4).map(|col| cell(1, col, "a")));
    assert_eq!(dump_cells(&parser), expected);
}

/// A sweep made while the main screen is shown keeps the links of the
/// retained alternate grid.
#[test]
fn ac6_a_sweep_on_the_main_screen_keeps_the_links_of_the_alternate_grid() {
    let mut parser = parser(
        20,
        4,
        format!("\x1b[?47h{OPEN_A}kept{CLOSE}\x1b[?47l").as_bytes(),
    );
    for i in 0..1100 {
        parser.process(format!("\x1b]8;;https://example.com/{i}\x1b\\").as_bytes());
    }
    parser.process(format!("{CLOSE}\x1b[?47h").as_bytes());
    assert!(parser.tracked_link_count() <= SWEEP_FLOOR);
    assert_eq!(
        dump_cells(&parser),
        (0..4).map(|col| cell(0, col, "a")).collect::<Vec<_>>()
    );
}

#[test]
fn ac6_the_same_parameters_and_uri_share_one_entry() {
    let parser = parser(
        20,
        4,
        format!("{ALT}{OPEN_A}a{CLOSE}{OPEN_A}b{OPEN_B}c").as_bytes(),
    );
    assert_eq!(parser.tracked_link_count(), 2);
}
