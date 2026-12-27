use super::*;
use crate::mux::scrollback_buffer::ScrollbackRingBuffer;
use crate::mux::session::pane::{MuxPane, PaneOutputTarget, SharedOutputTarget, new_shadow_parser};
use std::sync::Mutex as StdMutex;

fn make_test_pane_with_target(id: u32, output_target: SharedOutputTarget) -> MuxPane {
    MuxPane::new_test(id, 80, 24, output_target)
}

fn to_replay_segments(
    tuples: &[(usize, u16, u16)],
) -> Vec<term_core::terminal_core::ReplaySegment> {
    tuples
        .iter()
        .map(
            |&(offset, cols, rows)| term_core::terminal_core::ReplaySegment {
                offset: offset as u32,
                cols,
                rows,
            },
        )
        .collect()
}

/// AC-6 site-reach fixture: a wrapped ring whose last recorded segment dims
/// (80x24) diverge from the shadow parser's current live size (80x40), so
/// the wrap-aware dump block differs between a small probe capacity and the
/// legacy 10,000 default. Mirrors `seed_wrapped_diverging_ring_and_shadow`
/// in `handlers/tests.rs` and the analogous fixture in
/// `connection/tests.rs`.
fn seed_diverging_wrapped_pane(
    pane: &MuxPane,
) -> (Vec<u8>, Vec<(usize, u16, u16)>, Vec<u8>, (u16, u16)) {
    let mut pre = Vec::new();
    for i in 0..60u32 {
        pre.extend_from_slice(format!("line {i}\r\n").as_bytes());
    }
    let mut ring = ScrollbackRingBuffer::new(512);
    ring.attribute_write(80, 24, &pre);
    let (raw, segments, wrapped) = ring.read_segments_with_wrap_state();
    assert!(wrapped, "test prerequisite: the ring must have wrapped");
    *pane.scrollback.lock().unwrap() = ring;
    let shadow_dump = {
        let mut parser = pane.shadow_parser.lock().unwrap();
        parser.process(&pre);
        parser.resize(40, 80);
        parser.screen().contents_formatted()
    };
    (raw, segments, shadow_dump, (80u16, 40u16))
}

// ── AC-1 (FR1, FR10; TS-1): reproduction test, post-wrap main-buffer
// snapshot restore ────────────────────────────────────────────────────
//
// Committed BEFORE any production-code change (task plan "Reproduction
// first"). Pre-fix, this exact test body fails: `collect_reattach_data`'s
// visible-reattach path replays only the RETAINED tail of the pane's
// scrollback ring, which no longer contains the byte sequence that drew
// the header row (evicted once the ring wrapped) — the daemon's shadow
// parser still has it (it never evicts), but the pre-fix layout never
// draws from it for a main-buffer pane. Post-fix, the wrap-aware builder
// appends a dump block sourced from the shadow parser, restoring the
// header row. The test's code does not change between the two runs.

/// A `top`-like stream (task plan Design section): the header row is drawn
/// ONCE via absolute cursor positioning; every subsequent frame updates
/// only the process row (also via absolute positioning), never touching
/// row 0 again. This lets a small-capacity ring evict the header-drawing
/// bytes while the shadow parser (which never evicts) keeps the header in
/// its visible screen state.
fn synth_top_like_frames(frame_count: usize) -> Vec<Vec<u8>> {
    let mut frames = Vec::with_capacity(frame_count + 1);
    let mut header = Vec::new();
    header.extend_from_slice(b"\x1b[H\x1b[2J");
    header.extend_from_slice(b"\x1b[1;1H");
    header.extend_from_slice(
        b"PID USER      PR  NI    VIRT    RES    SHR S  %CPU %MEM     TIME+ COMMAND",
    );
    frames.push(header);
    for i in 0..frame_count {
        let mut frame = Vec::new();
        frame.extend_from_slice(b"\x1b[2;1H");
        frame.extend_from_slice(
            format!(
                "{:>5} user      20   0  123456  12345   1234 R  {:>4}  0.3   0:00.{:02} proc-{}",
                1000 + i,
                i % 100,
                i % 100,
                i
            )
            .as_bytes(),
        );
        frame.extend_from_slice(b"\x1b[K");
        frames.push(frame);
    }
    frames
}

/// AC-1: a visible reattach through `collect_reattach_data` restores the
/// shadow parser's header row once the pane's scrollback ring has evicted
/// the bytes that originally drew it.
#[tokio::test]
async fn wrapped_main_buffer_reattach_restores_the_shadow_parsers_header_row() {
    let cols: u16 = 80;
    let rows: u16 = 24;
    // Small enough that the top-like stream below overflows it well
    // before all frames are fed, so the header-drawing bytes are evicted.
    const SMALL_CAPACITY: usize = 2048;

    let mgr = Arc::new(Mutex::new(SessionManager::new()));
    let target: SharedOutputTarget = Arc::new(StdMutex::new(PaneOutputTarget::Detached {
        reason: DetachReason::NetworkDetach,
        owner: None,
    }));

    let session_id;
    {
        let mut m = mgr.lock().await;
        session_id = m.create_session("default".to_string());
        let wid = m.create_window(session_id, "shell".to_string()).unwrap();
        let pane = make_test_pane_with_target(1, target);

        // Fixture setup (Test Notes): replace the pane's ring with a
        // small-capacity one, record a resize marker at the pane dims
        // before writing (via `attribute_write`, which records one
        // automatically the first time it is called on a fresh ring), and
        // feed every byte to both the ring and the pane's shadow parser.
        *pane.scrollback.lock().unwrap() = ScrollbackRingBuffer::new(SMALL_CAPACITY);

        let frames = synth_top_like_frames(40);
        let mut cumulative: usize = 0;
        for frame in &frames {
            pane.scrollback
                .lock()
                .unwrap()
                .attribute_write(cols, rows, frame);
            pane.shadow_parser.lock().unwrap().process(frame);
            cumulative += frame.len();
        }

        // Precondition assertions (Design section).
        assert!(
            cumulative > SMALL_CAPACITY,
            "test prerequisite: cumulative bytes ({cumulative}) must exceed \
             the fixture ring's capacity ({SMALL_CAPACITY})"
        );
        {
            let parser = pane.shadow_parser.lock().unwrap();
            let header_text = parser.screen().rows(0, cols).next().unwrap_or_default();
            assert!(
                header_text.contains("PID"),
                "test prerequisite: shadow parser's screen must still show \
                 the header row, got {header_text:?}"
            );
        }

        let session = m.get_session_mut(session_id).unwrap();
        session.windows.get_mut(&wid).unwrap().add_pane(pane);
    }

    let (new_tx, _new_rx) = mpsc::channel::<PtyOutputChunk>(256);
    let (title_tx, _title_rx) = mpsc::channel::<(u32, String)>(16);
    let (kick_tx, _kick_rx) = oneshot::channel::<()>();
    let data =
        collect_reattach_data(&mgr, session_id, &new_tx, &title_tx, kick_tx, true, 10_000).await;
    assert_eq!(data.len(), 1);
    let (_pane_id, snapshot, segments) = &data[0];

    let mut core = term_core::terminal_core::TerminalCore::new(cols, rows, 10_000);
    core.reset_and_replay_segments(snapshot, &to_replay_segments(segments));
    let header_row = core.get_line_text(0);
    assert!(
        header_row.contains("PID"),
        "post-wrap reattach snapshot must restore the shadow parser's \
         header row; replayed row 0 was {header_row:?}"
    );
}

// ── TS-4 / TS-6: on-demand snapshot builder (FR1) ────────────────────

/// TS-4: the on-demand snapshot builder emits scrollback BEFORE the
/// shadow screen, matching the reattach construction (clear + scrollback
/// + shadow).
///
/// Driven through the `alt_screen = true` branch (parser is switched into
/// alt-screen mode before the screen bytes are fed) so the daemon vt100
/// dump is included in the assembled snapshot — that is the only branch
/// where the SCREEN-CONTENT byte-ordering assertion applies under the
/// main/alt split contract.
#[test]
fn build_shadow_parser_snapshot_emits_scrollback_before_screen() {
    let parser: SharedShadowParser = Arc::new(StdMutex::new(new_shadow_parser(24, 80)));
    // Flip the shadow parser into alt-screen mode before feeding the
    // screen bytes so build_snapshot_bytes follows the alt branch.
    parser.lock().unwrap().process(b"\x1b[?1049h");
    parser.lock().unwrap().process(b"SCREEN-CONTENT");
    let scrollback = b"HISTORY-LINE-ONE";

    let (snapshot, _segments) = build_shadow_parser_snapshot(&parser, scrollback, &[]);

    // Leading clear-and-home.
    assert!(
        snapshot.starts_with(b"\x1b[3J\x1b[H\x1b[2J"),
        "snapshot must start with ESC[3J ESC[H ESC[2J"
    );
    let find = |needle: &[u8]| {
        snapshot
            .windows(needle.len())
            .position(|w| w == needle)
            .unwrap_or_else(|| panic!("needle {:?} not found in snapshot", needle))
    };
    let scrollback_at = find(b"HISTORY-LINE-ONE");
    let screen_at = find(b"SCREEN-CONTENT");
    assert!(
        scrollback_at < screen_at,
        "scrollback ({scrollback_at}) must precede the shadow screen ({screen_at})"
    );
    // And the scrollback must come after the clear prefix.
    assert!(scrollback_at >= b"\x1b[3J\x1b[H\x1b[2J".len());
}

/// TS-6: an empty scrollback yields a valid clear + shadow snapshot
/// (no panic, history replays empty).
///
/// Driven through the `alt_screen = true` branch so the daemon vt100
/// shadow dump is included — the SCREEN-presence assertion is only
/// meaningful for that branch under the main/alt split contract. The
/// `alt_screen = false` empty case (clear + ESC[?1049l only) is covered
/// by `build_snapshot_bytes_layout_is_clear_scrollback_screen` and
/// `build_snapshot_bytes_main_buffer_omits_screen_part`.
#[test]
fn build_shadow_parser_snapshot_empty_scrollback_is_clear_plus_shadow() {
    let parser: SharedShadowParser = Arc::new(StdMutex::new(new_shadow_parser(24, 80)));
    parser.lock().unwrap().process(b"\x1b[?1049h");
    parser.lock().unwrap().process(b"ONLY-SCREEN");

    let (snapshot, _segments) = build_shadow_parser_snapshot(&parser, b"", &[]);

    assert!(snapshot.starts_with(b"\x1b[3J\x1b[H\x1b[2J"));
    assert!(
        snapshot
            .windows(b"ONLY-SCREEN".len())
            .any(|w| w == b"ONLY-SCREEN"),
        "shadow screen must still be present with empty scrollback"
    );
}

// ── Byte-layout helpers moved to `crate::mux::snapshot_bytes` ─────────
//
// The pure-byte tests for `build_snapshot_bytes` and
// `build_resume_snapshot_bytes` (strip / main-alt split / clear prefix /
// alt-mode toggle) live alongside the helpers in
// `src-tauri/src/mux/snapshot_bytes.rs`. The two
// `build_shadow_parser_snapshot_*` tests above stay here because they
// exercise the wrapper that funnels a `SharedShadowParser` through
// `build_snapshot_bytes`.

/// Test: collect_reattach_data returns entries for 2 panes in 2 windows.
/// Simulates the reattach scenario where both panes are in Connected(dead_tx) state.
#[tokio::test]
async fn test_collect_reattach_data_two_windows_connected_dead() {
    let mgr = Arc::new(Mutex::new(SessionManager::new()));

    // Set up: 1 session, 2 windows, each with 1 pane (Connected to dead channels)
    let (dead_tx1, _dead_rx1) = mpsc::channel::<PtyOutputChunk>(1);
    let (dead_tx2, _dead_rx2) = mpsc::channel::<PtyOutputChunk>(1);

    // Drop receivers to simulate dead channels
    drop(_dead_rx1);
    drop(_dead_rx2);

    let target1: SharedOutputTarget =
        Arc::new(StdMutex::new(PaneOutputTarget::Connected(dead_tx1)));
    let target2: SharedOutputTarget =
        Arc::new(StdMutex::new(PaneOutputTarget::Connected(dead_tx2)));

    let session_id;
    {
        let mut m = mgr.lock().await;
        session_id = m.create_session("default".to_string());
        let w1 = m.create_window(session_id, "shell".to_string()).unwrap();
        let w2 = m.create_window(session_id, "shell".to_string()).unwrap();

        let pane1 = make_test_pane_with_target(1, target1);
        let pane2 = make_test_pane_with_target(2, target2);

        let session = m.get_session_mut(session_id).unwrap();
        session.windows.get_mut(&w1).unwrap().add_pane(pane1);
        session.windows.get_mut(&w2).unwrap().add_pane(pane2);
    }

    // Verify session has 2 panes
    {
        let m = mgr.lock().await;
        let session = m.get_session(session_id).unwrap();
        assert_eq!(session.pane_count(), 2, "Session should have 2 panes");
        assert_eq!(session.window_count(), 2, "Session should have 2 windows");
    }

    // Create new channel for reattach
    let (new_tx, _new_rx) = mpsc::channel::<PtyOutputChunk>(256);

    // Call collect_reattach_data
    let (title_tx, _title_rx) = mpsc::channel::<(u32, String)>(16);
    let (kick_tx, _kick_rx) = oneshot::channel::<()>();
    let data =
        collect_reattach_data(&mgr, session_id, &new_tx, &title_tx, kick_tx, true, 10_000).await;

    // CRITICAL: Must return 2 entries
    assert_eq!(
        data.len(),
        2,
        "collect_reattach_data should return 2 entries for 2 panes"
    );

    // Verify pane IDs
    let mut pane_ids: Vec<u32> = data.iter().map(|(id, _, _)| *id).collect();
    pane_ids.sort();
    assert_eq!(pane_ids, vec![1, 2], "Should contain pane IDs 1 and 2");

    // Verify all buffers start with the reset sequence (screen restoration)
    for (_, buf, _) in &data {
        assert!(
            !buf.is_empty(),
            "Reattach data should include screen restoration"
        );
        assert!(
            buf.starts_with(b"\x1b[3J\x1b[H\x1b[2J"),
            "Reattach data should start with reset sequence"
        );
    }
}

/// Test: collect_reattach_data returns entries for panes in Detached state.
#[tokio::test]
async fn test_collect_reattach_data_two_windows_detached() {
    let mgr = Arc::new(Mutex::new(SessionManager::new()));

    let target1: SharedOutputTarget = Arc::new(StdMutex::new(PaneOutputTarget::Detached {
        reason: DetachReason::NetworkDetach,
        owner: None,
    }));
    let target2: SharedOutputTarget = Arc::new(StdMutex::new(PaneOutputTarget::Detached {
        reason: DetachReason::NetworkDetach,
        owner: None,
    }));

    let session_id;
    {
        let mut m = mgr.lock().await;
        session_id = m.create_session("default".to_string());
        let w1 = m.create_window(session_id, "shell".to_string()).unwrap();
        let w2 = m.create_window(session_id, "shell".to_string()).unwrap();

        let pane1 = make_test_pane_with_target(1, target1);
        pane1.scrollback.lock().unwrap().write(b"hello from pane 1");
        let pane2 = make_test_pane_with_target(2, target2);
        pane2.scrollback.lock().unwrap().write(b"hello from pane 2");

        let session = m.get_session_mut(session_id).unwrap();
        session.windows.get_mut(&w1).unwrap().add_pane(pane1);
        session.windows.get_mut(&w2).unwrap().add_pane(pane2);
    }

    let (new_tx, _new_rx) = mpsc::channel::<PtyOutputChunk>(256);
    let (title_tx, _title_rx) = mpsc::channel::<(u32, String)>(16);
    let (kick_tx, _kick_rx) = oneshot::channel::<()>();
    let data =
        collect_reattach_data(&mgr, session_id, &new_tx, &title_tx, kick_tx, true, 10_000).await;

    assert_eq!(
        data.len(),
        2,
        "collect_reattach_data should return 2 entries"
    );

    // Verify both have buffered data
    for (_, buf, _) in &data {
        assert!(!buf.is_empty(), "Detached panes should have buffered data");
    }
}

/// Test: collect_reattach_data skips exited panes.
#[tokio::test]
async fn test_collect_reattach_data_skips_exited() {
    let mgr = Arc::new(Mutex::new(SessionManager::new()));

    let (dead_tx, _) = mpsc::channel::<PtyOutputChunk>(1);
    let target1: SharedOutputTarget =
        Arc::new(StdMutex::new(PaneOutputTarget::Connected(dead_tx.clone())));
    let target2: SharedOutputTarget = Arc::new(StdMutex::new(PaneOutputTarget::Connected(dead_tx)));

    let session_id;
    {
        let mut m = mgr.lock().await;
        session_id = m.create_session("default".to_string());
        let w1 = m.create_window(session_id, "shell".to_string()).unwrap();
        let w2 = m.create_window(session_id, "shell".to_string()).unwrap();

        let pane1 = make_test_pane_with_target(1, target1);
        let mut pane2 = make_test_pane_with_target(2, target2);
        pane2.mark_exited(); // Mark pane 2 as exited

        let session = m.get_session_mut(session_id).unwrap();
        session.windows.get_mut(&w1).unwrap().add_pane(pane1);
        session.windows.get_mut(&w2).unwrap().add_pane(pane2);
    }

    let (new_tx, _new_rx) = mpsc::channel::<PtyOutputChunk>(256);
    let (title_tx, _title_rx) = mpsc::channel::<(u32, String)>(16);
    let (kick_tx, _kick_rx) = oneshot::channel::<()>();
    let data =
        collect_reattach_data(&mgr, session_id, &new_tx, &title_tx, kick_tx, true, 10_000).await;

    assert_eq!(
        data.len(),
        1,
        "Should only return 1 entry (pane 2 is exited)"
    );
    assert_eq!(data[0].0, 1, "Only pane 1 should be included");
}

/// TS-12: detach_session_panes must preserve the pane's title_sender
/// so the daemon-level title task keeps receiving OSC title updates
/// while no GUI is attached.
#[tokio::test]
async fn test_detach_session_panes_preserves_title_sender() {
    let mgr = Arc::new(Mutex::new(SessionManager::new()));
    let (pane_out_tx, _pane_out_rx) = mpsc::channel::<PtyOutputChunk>(16);
    let (title_tx, _title_rx) = mpsc::channel::<(u32, String)>(16);

    let target: SharedOutputTarget = Arc::new(StdMutex::new(PaneOutputTarget::Connected(
        pane_out_tx.clone(),
    )));

    let session_id;
    {
        let mut m = mgr.lock().await;
        session_id = m.create_session("default".to_string());
        let wid = m.create_window(session_id, "shell".to_string()).unwrap();
        let pane = make_test_pane_with_target(1, target);
        *pane.title_sender.lock().unwrap() = Some(title_tx.clone());
        m.get_session_mut(session_id)
            .unwrap()
            .windows
            .get_mut(&wid)
            .unwrap()
            .add_pane(pane);
    }

    detach_session_panes(&mgr, session_id, &pane_out_tx).await;

    let m = mgr.lock().await;
    let session = m.get_session(session_id).unwrap();
    let pane = session
        .windows
        .values()
        .next()
        .unwrap()
        .panes
        .values()
        .next()
        .unwrap();
    assert!(
        pane.title_sender.lock().unwrap().is_some(),
        "detach must not clear title_sender (daemon-level tx stays alive)"
    );
    assert!(matches!(
        *pane.output_target.lock().unwrap(),
        PaneOutputTarget::Detached { .. }
    ));
}

/// Test: a second reattach fires the kick sender installed by the first
/// reattach, signalling the prior client to detach.
#[tokio::test]
async fn test_collect_reattach_data_fires_old_kick() {
    let mgr = Arc::new(Mutex::new(SessionManager::new()));

    let (tx, _rx) = mpsc::channel::<PtyOutputChunk>(1);
    let target: SharedOutputTarget =
        Arc::new(StdMutex::new(PaneOutputTarget::Connected(tx.clone())));

    let session_id;
    {
        let mut m = mgr.lock().await;
        session_id = m.create_session("default".to_string());
        let wid = m.create_window(session_id, "shell".to_string()).unwrap();
        let pane = make_test_pane_with_target(1, target);
        m.get_session_mut(session_id)
            .unwrap()
            .windows
            .get_mut(&wid)
            .unwrap()
            .add_pane(pane);
    }

    let (tx1, _rx1) = mpsc::channel::<PtyOutputChunk>(256);
    let (title_tx, _title_rx) = mpsc::channel::<(u32, String)>(16);

    // First client attaches: installs kick1.
    let (kick_tx1, mut kick_rx1) = oneshot::channel::<()>();
    let _ = collect_reattach_data(&mgr, session_id, &tx1, &title_tx, kick_tx1, true, 10_000).await;

    // Receiver must still be pending (no kick yet).
    assert!(
        kick_rx1.try_recv().is_err(),
        "first client should not be kicked before second attach"
    );

    // Second client attaches: should fire kick1 and install kick2.
    let (tx2, _rx2) = mpsc::channel::<PtyOutputChunk>(256);
    let (kick_tx2, mut kick_rx2) = oneshot::channel::<()>();
    let _ = collect_reattach_data(&mgr, session_id, &tx2, &title_tx, kick_tx2, true, 10_000).await;

    // First client's kick_rx must now resolve with Ok(()).
    assert_eq!(
        kick_rx1.try_recv(),
        Ok(()),
        "second attach must fire first client's kick with Ok(())"
    );

    // Second client's kick_rx must still be pending.
    assert!(
        kick_rx2.try_recv().is_err(),
        "second client should not be kicked yet"
    );

    // Session must hold the second kick sender.
    let m = mgr.lock().await;
    assert!(
        m.get_session(session_id)
            .unwrap()
            .active_client_kick
            .is_some(),
        "session must hold the second kick sender"
    );
}

/// Regression: detach_session_panes must leave panes whose Connected(tx)
/// belongs to another connection alone. This guards against the race
/// where a kicked client's cleanup path would otherwise clobber the new
/// client's freshly-attached panes.
#[tokio::test]
async fn test_detach_session_panes_identity_scoped() {
    let mgr = Arc::new(Mutex::new(SessionManager::new()));

    // Client A owns the pane (Connected(tx_a)).
    let (tx_a, _rx_a) = mpsc::channel::<PtyOutputChunk>(16);
    // Client B is a different connection (different channel).
    let (tx_b, _rx_b) = mpsc::channel::<PtyOutputChunk>(16);

    let target: SharedOutputTarget =
        Arc::new(StdMutex::new(PaneOutputTarget::Connected(tx_a.clone())));

    let session_id;
    {
        let mut m = mgr.lock().await;
        session_id = m.create_session("default".to_string());
        let wid = m.create_window(session_id, "shell".to_string()).unwrap();
        let pane = make_test_pane_with_target(1, target);
        m.get_session_mut(session_id)
            .unwrap()
            .windows
            .get_mut(&wid)
            .unwrap()
            .add_pane(pane);
    }

    // Client B calls detach with its own tx. Must NOT detach pane owned by A.
    detach_session_panes(&mgr, session_id, &tx_b).await;
    {
        let m = mgr.lock().await;
        let pane = m
            .get_session(session_id)
            .unwrap()
            .windows
            .values()
            .next()
            .unwrap()
            .panes
            .values()
            .next()
            .unwrap();
        assert!(
            matches!(
                *pane.output_target.lock().unwrap(),
                PaneOutputTarget::Connected(_)
            ),
            "detach_session_panes must preserve pane owned by a different connection"
        );
    }

    // Now Client A calls detach with its own tx. MUST detach.
    detach_session_panes(&mgr, session_id, &tx_a).await;
    {
        let m = mgr.lock().await;
        let pane = m
            .get_session(session_id)
            .unwrap()
            .windows
            .values()
            .next()
            .unwrap()
            .panes
            .values()
            .next()
            .unwrap();
        assert!(
            matches!(
                *pane.output_target.lock().unwrap(),
                PaneOutputTarget::Detached { .. }
            ),
            "detach_session_panes must detach pane owned by caller"
        );
    }
}

/// Test: first attach with no prior client simply installs the kick.
#[tokio::test]
async fn test_collect_reattach_data_first_attach_no_old_kick() {
    let mgr = Arc::new(Mutex::new(SessionManager::new()));

    let (tx, _rx) = mpsc::channel::<PtyOutputChunk>(1);
    let target: SharedOutputTarget =
        Arc::new(StdMutex::new(PaneOutputTarget::Connected(tx.clone())));

    let session_id;
    {
        let mut m = mgr.lock().await;
        session_id = m.create_session("default".to_string());
        let wid = m.create_window(session_id, "shell".to_string()).unwrap();
        let pane = make_test_pane_with_target(1, target);
        m.get_session_mut(session_id)
            .unwrap()
            .windows
            .get_mut(&wid)
            .unwrap()
            .add_pane(pane);
    }

    let (new_tx, _new_rx) = mpsc::channel::<PtyOutputChunk>(256);
    let (title_tx, _title_rx) = mpsc::channel::<(u32, String)>(16);
    let (kick_tx, mut kick_rx) = oneshot::channel::<()>();
    let _ =
        collect_reattach_data(&mgr, session_id, &new_tx, &title_tx, kick_tx, true, 10_000).await;

    assert!(
        kick_rx.try_recv().is_err(),
        "no prior client, so new kick must remain pending"
    );
    let m = mgr.lock().await;
    assert!(
        m.get_session(session_id)
            .unwrap()
            .active_client_kick
            .is_some(),
        "session must hold the newly-installed kick sender"
    );
}

/// D6''' (round-6 rework, review round-5 finding `c1605e6978ee5e48`): a
/// pane whose ENCODED snapshot exceeds the single-frame limit must skip
/// its buffered history entirely (`PaneCreated` still arrives, so the
/// pane attaches) rather than falling back to segment-blind chunked
/// `PtyOutput` framing — that fallback discarded the segment table and
/// replayed the whole buffer at the client's CURRENT dimensions,
/// reproducing the coordinate-drift class this feature exists to close
/// for any oversize resize-spanning buffer. A single oversized frame
/// would ALSO make the codec encoder fail and tear the connection down,
/// which is exactly why this size check exists at all.
///
/// Confirmed to fail pre-fix: the old fallback emitted 3 `PtyOutput`
/// chunks reassembling to the original buffer — this test's "no further
/// frames" assertion would have seen the first chunk instead.
///
/// task0001/task0003: `send_reattach_data` now admits through an
/// `OutboundAdmission` (the GUI loop's single outbound admission
/// component, wrapping a plain channel here) rather than sending over
/// a real socket — no codec round-trip is exercised here any more
/// (that is covered separately by `codec.rs`'s own tests and the
/// connection-level tests in `connection.rs`), so the harness
/// simplifies to a plain channel with no spawned task needed.
#[tokio::test]
async fn test_send_reattach_data_skips_history_for_oversize_buffer() {
    let (tx, mut rx) = mpsc::channel::<MuxMessage>(4);
    let mut admission = OutboundAdmission::new(tx);

    // Payload that spans just over two full chunks — its ENCODED form
    // exceeds `MAX_SNAPSHOT_FRAME_PAYLOAD`.
    let payload_len = REATTACH_CHUNK_SIZE * 2 + 123;
    let big: Vec<u8> = (0..payload_len).map(|i| (i % 251) as u8).collect();
    let reattach_data = vec![(42u32, big.clone(), Vec::new())];

    send_reattach_data(&mut admission, &reattach_data)
        .await
        .expect("send_reattach_data ok");
    drop(admission);

    // First (and only) frame: PaneCreated — the pane still attaches.
    let first = rx.recv().await.unwrap();
    assert_eq!(first.msg_type, MessageType::PaneCreated);
    assert_eq!(first.pane_id, 42);

    // No history frames follow.
    assert!(
        rx.recv().await.is_none(),
        "unexpected extra frame for an oversize buffer"
    );
}

/// Empty buffer emits PaneCreated and nothing else.
#[tokio::test]
async fn test_send_reattach_data_empty_buffer_emits_only_pane_created() {
    let (tx, mut rx) = mpsc::channel::<MuxMessage>(4);
    let mut admission = OutboundAdmission::new(tx);

    let reattach_data = vec![(7u32, Vec::<u8>::new(), Vec::new())];
    send_reattach_data(&mut admission, &reattach_data)
        .await
        .expect("send_reattach_data ok");
    drop(admission);

    let first = rx.recv().await.unwrap();
    assert_eq!(first.msg_type, MessageType::PaneCreated);
    assert_eq!(first.pane_id, 7);

    assert!(rx.recv().await.is_none(), "unexpected extra frame");
}

/// review round-1 rework, finding 20b2bed0aaf48f94 / task0002 AC-6: a
/// normal-sized (well under `REATTACH_CHUNK_SIZE`) non-empty buffer is
/// sent as ONE `MessageType::SnapshotRestore` frame — not chunked
/// `PtyOutput` — so the client routes it through the segment-aware
/// `reset_and_replay_segments` path (task0004 round-4 rework D1'). The
/// wire payload is the D1'-encoded form
/// (`mux_ipc::protocol::encode_snapshot_payload`); decoding it back must
/// recover the original bytes with no segments (this test supplies
/// none).
#[tokio::test]
async fn test_send_reattach_data_sends_snapshot_restore_for_normal_sized_buffer() {
    let (tx, mut rx) = mpsc::channel::<MuxMessage>(4);
    let mut admission = OutboundAdmission::new(tx);

    let payload = b"\x1b[3J\x1b[H\x1b[2Jsome scrollback bytes".to_vec();
    let reattach_data = vec![(9u32, payload.clone(), Vec::new())];
    send_reattach_data(&mut admission, &reattach_data)
        .await
        .expect("send_reattach_data ok");
    drop(admission);

    let first = rx.recv().await.unwrap();
    assert_eq!(first.msg_type, MessageType::PaneCreated);
    assert_eq!(first.pane_id, 9);

    let second = rx.recv().await.unwrap();
    assert_eq!(second.msg_type, MessageType::SnapshotRestore);
    assert_eq!(second.pane_id, 9);
    let (segments, content) = mux_ipc::protocol::decode_snapshot_payload(&second.payload);
    assert!(segments.is_empty());
    assert_eq!(content, payload.as_slice());
}

/// End-to-end companion to the above: a reattach snapshot whose
/// structural segments (task0004 round-4 rework D1') describe a
/// mid-stream dimension change, sent through `send_reattach_data` and
/// recognized as `SnapshotRestore`, decodes back to the same segments
/// (`mux_ipc::protocol::decode_snapshot_payload`),
/// and — once fed through `TerminalCore::reset_and_replay_segments`,
/// mirroring what `apply_mux_message` does for that arm — actually
/// resizes the replay core mid-drain (witnessed via
/// `reflow_call_count`, since the final size always equals the
/// caller's target regardless of what happened mid-stream). This is
/// the behavior the old `PtyOutput` framing could not provide (the
/// live path never calls `reset_and_replay_segments`).
#[tokio::test]
async fn test_send_reattach_data_snapshot_restore_payload_is_segment_interpretable() {
    let (tx, mut rx) = mpsc::channel::<MuxMessage>(4);
    let mut admission = OutboundAdmission::new(tx);

    let before = b"before\r\n".to_vec();
    let after = b"after\r\n".to_vec();
    let mut scrollback = before.clone();
    scrollback.extend_from_slice(&after);
    let segments = vec![(0usize, 80u16, 24u16), (before.len(), 100u16, 30u16)];
    let (snapshot, snapshot_segments) =
        build_snapshot_bytes(&scrollback, &segments, b"", false, (80, 24));
    let reattach_data = vec![(3u32, snapshot, snapshot_segments)];

    send_reattach_data(&mut admission, &reattach_data)
        .await
        .expect("send_reattach_data ok");
    drop(admission);

    let _pane_created = rx.recv().await.unwrap();
    let snapshot_frame = rx.recv().await.unwrap();
    assert_eq!(snapshot_frame.msg_type, MessageType::SnapshotRestore);

    let (dim_segments, content) =
        mux_ipc::protocol::decode_snapshot_payload(&snapshot_frame.payload);
    assert!(
        !dim_segments.is_empty(),
        "the mid-stream dimension segment must survive encode/decode"
    );
    let replay_segments: Vec<term_core::terminal_core::ReplaySegment> = dim_segments
        .iter()
        .map(|d| term_core::terminal_core::ReplaySegment {
            offset: d.offset,
            cols: d.cols,
            rows: d.rows,
        })
        .collect();

    let mut core = term_core::terminal_core::TerminalCore::new(80, 24, 1000);
    let before_reflows = core.reflow_call_count();
    core.reset_and_replay_segments(content, &replay_segments);
    assert!(
        core.reflow_call_count() > before_reflows,
        "the mid-stream segment must actually trigger a resize during replay"
    );
    assert_eq!(
        core.cols(),
        80,
        "core must end back at the caller's original size"
    );
    assert_eq!(core.rows(), 24);
}

/// task0003 AC-5 (D7, review round-2 finding `98eec9bbef67704a`) /
/// task0004 AC-10 (D4', review round-3 finding `ea222e74bb0a046c`): a
/// reattach snapshot ABOVE the OLD 8 MiB chunking threshold (and
/// comfortably fitting the CURRENT `MAX_SNAPSHOT_FRAME_PAYLOAD`
/// derived-from-the-protocol-limit threshold) still goes out as ONE
/// `SnapshotRestore` frame (not split into segment-blind `PtyOutput`
/// chunks) and replays with its dimension segments honored — exactly
/// as a smaller snapshot does. Uses the same cursor-addressed
/// coordinate-drift technique `mux::ipc::pty_spawn`'s
/// `tui_cursor_addressed_recording_replays_without_cross_line_mixing`
/// test proves catches genuinely dropped segment attribution, padded
/// well past the old threshold with plain scrollback content.
#[tokio::test]
async fn test_send_reattach_data_above_old_chunking_threshold_still_segment_aware() {
    let (tx, mut rx) = mpsc::channel::<MuxMessage>(4);
    let mut admission = OutboundAdmission::new(tx);

    const OLD_CHUNK_THRESHOLD: usize = 8 * 1024 * 1024;

    let cols: u16 = 100;
    let rows_a: u16 = 32;
    let rows_b: u16 = 30;
    let mut recording = Vec::new();
    for i in 0..rows_a.max(rows_b) + 20 {
        recording.extend_from_slice(format!("chat history line {i}\r\n").as_bytes());
    }
    recording.extend_from_slice(b"\n\x1b7");
    recording.extend_from_slice(format!("\x1b[0;{}r", rows_a - 1).as_bytes());
    recording.extend_from_slice(b"\x1b8\x1b[1A");
    for tick in 0..3u32 {
        recording.extend_from_slice(format!("chat reply A line {tick}\r\n").as_bytes());
        recording
            .extend_from_slice(format!("\x1b7\x1b[{rows_a};0fSTATUS-A[{tick}]\x1b8").as_bytes());
    }
    let mid_offset = recording.len();
    recording.extend_from_slice(b"\n\x1b7");
    recording.extend_from_slice(format!("\x1b[0;{}r", rows_b - 1).as_bytes());
    recording.extend_from_slice(b"\x1b8\x1b[1A");
    for tick in 0..3u32 {
        recording.extend_from_slice(format!("chat reply B line {tick}\r\n").as_bytes());
        recording
            .extend_from_slice(format!("\x1b7\x1b[{rows_b};0fSTATUS-B[{tick}]\x1b8").as_bytes());
    }
    // Pad (as plain scrollback content, no segment authority attached)
    // past the OLD chunking threshold.
    while recording.len() < OLD_CHUNK_THRESHOLD + 1024 {
        recording.extend_from_slice(b"padding line to grow past the old threshold\r\n");
    }
    let segments = vec![(0usize, cols, rows_a), (mid_offset, cols, rows_b)];
    let (snapshot, snapshot_segments) =
        build_snapshot_bytes(&recording, &segments, b"", false, (80, 24));
    assert!(
        snapshot.len() > OLD_CHUNK_THRESHOLD,
        "test prerequisite: snapshot must exceed the OLD chunking threshold"
    );
    assert!(
        snapshot.len() <= REATTACH_CHUNK_SIZE,
        "test prerequisite: snapshot must still fit the CURRENT single-frame \
         threshold (derived from the protocol's actual payload limit)"
    );

    let reattach_data = vec![(5u32, snapshot, snapshot_segments)];
    send_reattach_data(&mut admission, &reattach_data)
        .await
        .expect("send_reattach_data ok");
    drop(admission);

    let _pane_created = rx.recv().await.unwrap();
    let frame = rx.recv().await.unwrap();
    assert_eq!(
        frame.msg_type,
        MessageType::SnapshotRestore,
        "a snapshot above the OLD chunking threshold must still arrive \
         as a single segment-aware SnapshotRestore frame, not chunked \
         PtyOutput"
    );

    let (dim_segments, content) = mux_ipc::protocol::decode_snapshot_payload(&frame.payload);
    let replay_segments: Vec<term_core::terminal_core::ReplaySegment> = dim_segments
        .iter()
        .map(|d| term_core::terminal_core::ReplaySegment {
            offset: d.offset,
            cols: d.cols,
            rows: d.rows,
        })
        .collect();
    let mut core = term_core::terminal_core::TerminalCore::new(cols, rows_a, 10_000);
    core.reset_and_replay_segments(content, &replay_segments);
    let mut tainted = Vec::new();
    for r in 0..rows_a {
        let line = core.get_line_text(r);
        if line.contains("STATUS-") && line.contains(" line ") {
            tainted.push(format!("row {r}: {line}"));
        }
    }
    assert!(
        tainted.is_empty(),
        "a snapshot above the old chunking threshold must replay with \
         its dimension segments honored — zero cross-phase-mixed rows, got \
         {tainted:?}"
    );
}

/// Test: session_list reports correct pane_count for multi-window session.
#[tokio::test]
async fn test_session_list_pane_count_multi_window() {
    let mgr = Arc::new(Mutex::new(SessionManager::new()));

    {
        let mut m = mgr.lock().await;
        let session_id = m.create_session("default".to_string());
        let w1 = m.create_window(session_id, "shell".to_string()).unwrap();
        let w2 = m.create_window(session_id, "shell".to_string()).unwrap();

        let (tx, _rx) = mpsc::channel::<PtyOutputChunk>(1);
        let t1: SharedOutputTarget =
            Arc::new(StdMutex::new(PaneOutputTarget::Connected(tx.clone())));
        let t2: SharedOutputTarget = Arc::new(StdMutex::new(PaneOutputTarget::Connected(tx)));

        let pane1 = make_test_pane_with_target(1, t1);
        let pane2 = make_test_pane_with_target(2, t2);

        let session = m.get_session_mut(session_id).unwrap();
        session.windows.get_mut(&w1).unwrap().add_pane(pane1);
        session.windows.get_mut(&w2).unwrap().add_pane(pane2);

        let list = m.session_list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].pane_count, 2, "Session should report 2 panes");
        assert_eq!(list[0].window_count, 2, "Session should report 2 windows");
    }
}

/// TS-20 (revised): collect_reattach_data must NOT concatenate the per-pane
/// `raw_passthrough` buffer onto the resume snapshot — replaying the
/// captured image / Markdown OSC sequences would re-spawn viewers /
/// re-render inline images on every window switch. The buffer must still be
/// drained + cleared so it does not leak across the next detach cycle.
/// Plain-text ring history is still restored.
#[tokio::test]
async fn test_collect_reattach_data_drops_raw_passthrough_and_clears_it() {
    let mgr = Arc::new(Mutex::new(SessionManager::new()));

    let target: SharedOutputTarget = Arc::new(StdMutex::new(PaneOutputTarget::Detached {
        reason: DetachReason::NetworkDetach,
        owner: None,
    }));

    let session_id;
    {
        let mut m = mgr.lock().await;
        session_id = m.create_session("default".to_string());
        let wid = m.create_window(session_id, "shell".to_string()).unwrap();
        let pane = make_test_pane_with_target(1, target);
        // Seed scrollback + shadow + raw_passthrough as the reader would.
        pane.scrollback.lock().unwrap().write(b"buffered-from-ring");
        pane.shadow_parser
            .lock()
            .unwrap()
            .process(b"shadow-content");
        pane.raw_passthrough
            .lock()
            .unwrap()
            .append(b"\x1b_Gi=42;PNG-bytes\x1b\\");
        m.get_session_mut(session_id)
            .unwrap()
            .windows
            .get_mut(&wid)
            .unwrap()
            .add_pane(pane);
    }

    let (new_tx, _new_rx) = mpsc::channel::<PtyOutputChunk>(256);
    let (title_tx, _title_rx) = mpsc::channel::<(u32, String)>(16);
    let (kick_tx, _kick_rx) = oneshot::channel::<()>();
    let data =
        collect_reattach_data(&mgr, session_id, &new_tx, &title_tx, kick_tx, true, 10_000).await;

    assert_eq!(data.len(), 1, "expected 1 entry");
    let (pane_id, snapshot, _segments) = &data[0];
    assert_eq!(*pane_id, 1);
    assert!(snapshot.starts_with(b"\x1b[3J\x1b[H\x1b[2J"));
    // The captured passthrough sequence must NOT be in the snapshot.
    let needle = b"\x1b_Gi=42;PNG-bytes\x1b\\";
    assert!(
        !snapshot.windows(needle.len()).any(|w| w == needle),
        "reattach snapshot must NOT include captured passthrough sequence"
    );
    // The plain-text ring data must still be present.
    assert!(
        snapshot
            .windows(b"buffered-from-ring".len())
            .any(|w| w == b"buffered-from-ring"),
        "reattach snapshot must include ring data"
    );

    // raw_passthrough must be drained — otherwise the next detach cycle
    // would carry stale bytes.
    let m = mgr.lock().await;
    let session = m.get_session(session_id).unwrap();
    let pane = session
        .windows
        .values()
        .next()
        .unwrap()
        .panes
        .values()
        .next()
        .unwrap();
    assert_eq!(
        pane.raw_passthrough.lock().unwrap().len(),
        0,
        "raw_passthrough must be cleared after collect_reattach_data"
    );
}

/// F4: hidden reattach must NOT switch panes to Connected and must NOT
/// drain ring/raw_passthrough. The returned tuples carry empty bytes so
/// `send_reattach_data` emits only `PaneCreated` (no `PtyOutput`).
#[tokio::test]
async fn test_collect_reattach_data_hidden_keeps_detached_and_skips_snapshot() {
    let mgr = Arc::new(Mutex::new(SessionManager::new()));

    let target: SharedOutputTarget = Arc::new(StdMutex::new(PaneOutputTarget::Detached {
        reason: DetachReason::NetworkDetach,
        owner: None,
    }));

    let session_id;
    let pane_scrollback;
    {
        let mut m = mgr.lock().await;
        session_id = m.create_session("default".to_string());
        let wid = m.create_window(session_id, "shell".to_string()).unwrap();
        let pane = make_test_pane_with_target(1, target.clone());
        pane.scrollback.lock().unwrap().write(b"buffered-from-ring");
        pane.shadow_parser.lock().unwrap().process(b"shadow-state");
        pane.raw_passthrough
            .lock()
            .unwrap()
            .append(b"\x1b_Gi=99;ZZ\x1b\\");
        pane_scrollback = pane.scrollback.clone();
        m.get_session_mut(session_id)
            .unwrap()
            .windows
            .get_mut(&wid)
            .unwrap()
            .add_pane(pane);
    }

    let (new_tx, _new_rx) = mpsc::channel::<PtyOutputChunk>(256);
    let (title_tx, _title_rx) = mpsc::channel::<(u32, String)>(16);
    let (kick_tx, _kick_rx) = oneshot::channel::<()>();
    let data =
        collect_reattach_data(&mgr, session_id, &new_tx, &title_tx, kick_tx, false, 10_000).await;

    assert_eq!(data.len(), 1, "one entry for the live pane");
    let (pane_id, snapshot, _segments) = &data[0];
    assert_eq!(*pane_id, 1);
    assert!(
        snapshot.is_empty(),
        "hidden reattach must defer the snapshot (got {}B)",
        snapshot.len()
    );

    // Pane stayed Detached, owner adopted, reason is HiddenByVisibility.
    match &*target.lock().unwrap() {
        PaneOutputTarget::Detached { reason, owner, .. } => {
            assert_eq!(*reason, DetachReason::HiddenByVisibility);
            let owner = owner.as_ref().expect("owner must be set to caller");
            assert!(owner.same_channel(&new_tx));
        }
        _ => panic!("hidden reattach must keep pane Detached"),
    }
    // Scrollback + raw_passthrough must be preserved (NOT drained).
    let buf = pane_scrollback.lock().unwrap().read_all();
    assert!(
        buf.windows(b"buffered-from-ring".len())
            .any(|w| w == b"buffered-from-ring"),
        "scrollback must still hold buffered bytes"
    );
    let m = mgr.lock().await;
    let pane = m
        .get_session(session_id)
        .unwrap()
        .windows
        .values()
        .next()
        .unwrap()
        .panes
        .values()
        .next()
        .unwrap();
    assert!(
        matches!(
            &*pane.output_target.lock().unwrap(),
            PaneOutputTarget::Detached { .. }
        ),
        "expected Detached after hidden reattach"
    );
    assert!(
        !pane.raw_passthrough.lock().unwrap().is_empty(),
        "raw_passthrough must NOT be cleared on hidden reattach"
    );
}

/// F4: a previously Connected pane (e.g. owned by an earlier client
/// that did not detach cleanly) must still drop into Detached on a
/// hidden reattach.
#[tokio::test]
async fn test_collect_reattach_data_hidden_demotes_connected_to_detached() {
    let mgr = Arc::new(Mutex::new(SessionManager::new()));

    let (dead_tx, _dead_rx) = mpsc::channel::<PtyOutputChunk>(1);
    let target: SharedOutputTarget = Arc::new(StdMutex::new(PaneOutputTarget::Connected(dead_tx)));

    let session_id;
    {
        let mut m = mgr.lock().await;
        session_id = m.create_session("default".to_string());
        let wid = m.create_window(session_id, "shell".to_string()).unwrap();
        let pane = make_test_pane_with_target(1, target.clone());
        m.get_session_mut(session_id)
            .unwrap()
            .windows
            .get_mut(&wid)
            .unwrap()
            .add_pane(pane);
    }

    let (new_tx, _new_rx) = mpsc::channel::<PtyOutputChunk>(256);
    let (title_tx, _title_rx) = mpsc::channel::<(u32, String)>(16);
    let (kick_tx, _kick_rx) = oneshot::channel::<()>();
    let data =
        collect_reattach_data(&mgr, session_id, &new_tx, &title_tx, kick_tx, false, 10_000).await;
    assert_eq!(data.len(), 1);
    assert!(data[0].1.is_empty());

    match &*target.lock().unwrap() {
        PaneOutputTarget::Detached { reason, owner, .. } => {
            assert_eq!(*reason, DetachReason::HiddenByVisibility);
            let owner = owner.as_ref().expect("owner must be set");
            assert!(owner.same_channel(&new_tx));
        }
        _ => panic!("expected Detached"),
    }
}

/// F4: visible reattach after a hidden reattach: SetVisibility(true)
/// in the meantime would be the production trigger, but at the
/// `collect_reattach_data` level the simpler invariant is that
/// `visible=true` continues to flip the pane to Connected and drain.
/// Already covered by the existing
/// `test_collect_reattach_data_two_windows_detached` etc., so we add
/// a focused round-trip: hidden reattach then visible reattach must
/// produce exactly one non-empty snapshot.
#[tokio::test]
async fn test_collect_reattach_data_hidden_then_visible_round_trip() {
    let mgr = Arc::new(Mutex::new(SessionManager::new()));

    let target: SharedOutputTarget = Arc::new(StdMutex::new(PaneOutputTarget::Detached {
        reason: DetachReason::NetworkDetach,
        owner: None,
    }));

    let session_id;
    {
        let mut m = mgr.lock().await;
        session_id = m.create_session("default".to_string());
        let wid = m.create_window(session_id, "shell".to_string()).unwrap();
        let pane = make_test_pane_with_target(1, target.clone());
        pane.scrollback.lock().unwrap().write(b"ring-bytes");
        pane.shadow_parser.lock().unwrap().process(b"shadow-x");
        m.get_session_mut(session_id)
            .unwrap()
            .windows
            .get_mut(&wid)
            .unwrap()
            .add_pane(pane);
    }

    let (new_tx, _new_rx) = mpsc::channel::<PtyOutputChunk>(256);
    let (title_tx, _title_rx) = mpsc::channel::<(u32, String)>(16);

    // Hidden reattach: empty payload, pane stays Detached.
    let (kick_tx, _kick_rx) = oneshot::channel::<()>();
    let data1 =
        collect_reattach_data(&mgr, session_id, &new_tx, &title_tx, kick_tx, false, 10_000).await;
    assert!(data1[0].1.is_empty());

    // Visible reattach immediately after: pane flips Connected, full snapshot returned.
    let (kick_tx2, _kick_rx2) = oneshot::channel::<()>();
    let data2 =
        collect_reattach_data(&mgr, session_id, &new_tx, &title_tx, kick_tx2, true, 10_000).await;
    assert_eq!(data2.len(), 1);
    let (_pid, snapshot, _segments) = &data2[0];
    assert!(snapshot.starts_with(b"\x1b[3J\x1b[H\x1b[2J"));
    assert!(
        snapshot
            .windows(b"ring-bytes".len())
            .any(|w| w == b"ring-bytes"),
        "visible reattach must include ring data captured during hidden window"
    );
    assert!(matches!(
        *target.lock().unwrap(),
        PaneOutputTarget::Connected(_)
    ));
}

/// AC-6: a visible reattach through `collect_reattach_data` passes its
/// `probe_capacity` argument all the way to the wrap-aware snapshot builder
/// (`build_snapshot_bytes_for_ring`) it calls internally.
#[tokio::test]
async fn collect_reattach_data_visible_reattach_site_reach_uses_the_passed_probe_capacity() {
    let mgr = Arc::new(Mutex::new(SessionManager::new()));
    let target: SharedOutputTarget = Arc::new(StdMutex::new(PaneOutputTarget::Detached {
        reason: DetachReason::NetworkDetach,
        owner: None,
    }));

    let session_id;
    let (raw, segments, shadow_dump, current_dims);
    {
        let mut m = mgr.lock().await;
        session_id = m.create_session("default".to_string());
        let wid = m.create_window(session_id, "shell".to_string()).unwrap();
        let pane = make_test_pane_with_target(1, target);
        (raw, segments, shadow_dump, current_dims) = seed_diverging_wrapped_pane(&pane);
        m.get_session_mut(session_id)
            .unwrap()
            .windows
            .get_mut(&wid)
            .unwrap()
            .add_pane(pane);
    }

    let (new_tx, _new_rx) = mpsc::channel::<PtyOutputChunk>(256);
    let (title_tx, _title_rx) = mpsc::channel::<(u32, String)>(16);
    let (kick_tx, _kick_rx) = oneshot::channel::<()>();
    let data = collect_reattach_data(&mgr, session_id, &new_tx, &title_tx, kick_tx, true, 5).await;
    assert_eq!(data.len(), 1);
    let (_pane_id, snapshot, snapshot_segments) = &data[0];

    let (expected_payload_5, expected_segments_5) =
        build_snapshot_bytes_for_ring(&raw, &segments, &shadow_dump, false, true, current_dims, 5);
    let (expected_payload_10k, _) = build_snapshot_bytes_for_ring(
        &raw,
        &segments,
        &shadow_dump,
        false,
        true,
        current_dims,
        10_000,
    );

    assert_eq!(
        snapshot, &expected_payload_5,
        "collect_reattach_data's visible-reattach snapshot must match the \
         builder output at the passed probe_capacity (5)"
    );
    assert_eq!(snapshot_segments, &expected_segments_5);
    assert_ne!(
        snapshot, &expected_payload_10k,
        "the passed probe_capacity (5) must actually reach the builder, not \
         silently fall back to the legacy 10,000 default"
    );
}

/// mux-snapshot-output-boundary task0002, AC-2 (FR3, FR5, NFR2, NFR3;
/// TS-16), "Deliverable pane": a visible reattach of a normal-sized pane
/// records the boundary for the new destination, and `send_reattach_data`
/// given the returned data admits a `SnapshotRestore` frame whose payload
/// equals `encode_snapshot_segments` of the returned bytes and segments —
/// the two independent size-policy checks (the arithmetic one in
/// `collect_reattach_data`, the real-encode one in `send_reattach_data`)
/// agree on this pane.
#[tokio::test]
async fn collect_reattach_data_records_boundary_and_send_reattach_data_admits_snapshot_restore_for_a_deliverable_pane()
 {
    let mgr = Arc::new(Mutex::new(SessionManager::new()));
    let (old_tx, _old_rx) = mpsc::channel::<PtyOutputChunk>(16);
    let target: SharedOutputTarget = Arc::new(StdMutex::new(PaneOutputTarget::Connected(old_tx)));

    let session_id;
    let output_capture;
    {
        let mut m = mgr.lock().await;
        session_id = m.create_session("default".to_string());
        let wid = m.create_window(session_id, "shell".to_string()).unwrap();
        let pane = make_test_pane_with_target(1, target);
        pane.scrollback
            .lock()
            .unwrap()
            .write(b"normal sized history\r\n");
        output_capture = pane.output_capture.clone();
        m.get_session_mut(session_id)
            .unwrap()
            .windows
            .get_mut(&wid)
            .unwrap()
            .add_pane(pane);
    }

    let (new_tx, _new_rx) = mpsc::channel::<PtyOutputChunk>(256);
    let (title_tx, _title_rx) = mpsc::channel::<(u32, String)>(16);
    let (kick_tx, _kick_rx) = oneshot::channel::<()>();
    let data =
        collect_reattach_data(&mgr, session_id, &new_tx, &title_tx, kick_tx, true, 10_000).await;
    assert_eq!(data.len(), 1);
    let (pane_id, bytes, segments) = data[0].clone();
    assert_eq!(pane_id, 1);

    // `is_boundary_covered(&tx, 0)` is true exactly when SOME entry exists
    // for `tx` (any recorded boundary, being a `u64`, covers 0) — the same
    // idiom `handle_request_pane_snapshot`'s tests already use.
    assert!(
        output_capture.is_boundary_covered(&new_tx, 0),
        "a deliverable pane's visible reattach must record a boundary for \
         the new destination"
    );

    let (frame_tx, mut frame_rx) = mpsc::channel::<MuxMessage>(4);
    let mut admission = OutboundAdmission::new(frame_tx);
    send_reattach_data(&mut admission, &data)
        .await
        .expect("send_reattach_data ok");
    drop(admission);

    let _pane_created = frame_rx.recv().await.unwrap();
    let snapshot_frame = frame_rx.recv().await.unwrap();
    assert_eq!(snapshot_frame.msg_type, MessageType::SnapshotRestore);
    let expected = crate::mux::session::pane::encode_snapshot_segments(&bytes, &segments);
    assert_eq!(
        snapshot_frame.payload, expected,
        "send_reattach_data's SnapshotRestore payload must equal \
         encode_snapshot_segments of collect_reattach_data's returned \
         bytes and segments"
    );
}

// ── mux-suppressed-output-round2-fixes task0004 (FR8): the visible
//    reattach records the construct of the payload it returns ─────────────

/// AC-3 / AC-6: a deliverable visible reattach records, together with the
/// boundary, the construct decided from the payload `collect_reattach_data`
/// returns. That payload ends in the trailing screen-switch sequence, so the
/// recorded construct is none for every tail kind the ring ends in, and the
/// returned bytes are byte-identical to the assembly function's output.
#[tokio::test]
async fn collect_reattach_data_records_the_construct_of_the_payload_it_returns() {
    for (name, ring_bytes) in [
        ("cut utf-8", [b"abc".as_slice(), &[0xe4, 0xb8]].concat()),
        ("esc paren", [b"abc".as_slice(), &[0x1b, b'(']].concat()),
        ("cut csi", [b"abc".as_slice(), &[0x1b, b'[', b'3']].concat()),
    ] {
        let mgr = Arc::new(Mutex::new(SessionManager::new()));
        let (old_tx, _old_rx) = mpsc::channel::<PtyOutputChunk>(16);
        let target: SharedOutputTarget =
            Arc::new(StdMutex::new(PaneOutputTarget::Connected(old_tx)));
        let session_id;
        let output_capture;
        let expected;
        {
            let mut m = mgr.lock().await;
            session_id = m.create_session("default".to_string());
            let wid = m.create_window(session_id, "shell".to_string()).unwrap();
            let pane = make_test_pane_with_target(1, target);
            pane.scrollback.lock().unwrap().write(&ring_bytes);
            pane.shadow_parser.lock().unwrap().process(&ring_bytes);
            output_capture = pane.output_capture.clone();
            expected = {
                let (ring, segments, wrapped) = pane
                    .scrollback
                    .lock()
                    .unwrap()
                    .read_segments_with_wrap_state();
                let (screen, alt, dims) = {
                    let parser = pane.shadow_parser.lock().unwrap();
                    let (rows, cols) = parser.screen().size();
                    let alt = parser.screen().alternate_screen();
                    let screen = if alt || wrapped {
                        parser.screen().contents_formatted()
                    } else {
                        Vec::new()
                    };
                    (screen, alt, (cols, rows))
                };
                crate::mux::snapshot_bytes::build_snapshot_bytes_for_ring(
                    &ring, &segments, &screen, alt, wrapped, dims, 10_000,
                )
            };
            m.get_session_mut(session_id)
                .unwrap()
                .windows
                .get_mut(&wid)
                .unwrap()
                .add_pane(pane);
        }
        assert!(
            expected.0.ends_with(b"\x1b[?1049l"),
            "{name}: test prerequisite: a reattach main snapshot ends in the switch sequence"
        );

        let (new_tx, _new_rx) = mpsc::channel::<PtyOutputChunk>(256);
        let (title_tx, _title_rx) = mpsc::channel::<(u32, String)>(16);
        let (kick_tx, _kick_rx) = oneshot::channel::<()>();
        let data =
            collect_reattach_data(&mgr, session_id, &new_tx, &title_tx, kick_tx, true, 10_000)
                .await;
        let (_, bytes, segments) = data[0].clone();
        assert_eq!(bytes, expected.0, "{name}: payload bytes unchanged");
        assert_eq!(segments, expected.1, "{name}: payload segments unchanged");

        assert_eq!(
            output_capture
                .boundary_cover(&new_tx, 0)
                .map(|c| c.construct),
            Some(crate::mux::snapshot_tail::trailing_construct_bytes(&bytes)),
            "{name}: the construct of the returned payload is recorded with the boundary"
        );
        assert_eq!(
            output_capture
                .boundary_cover(&new_tx, 0)
                .map(|c| c.construct),
            Some(None),
            "{name}: a payload ending in the switch sequence carries nothing"
        );
    }
}

/// AC-2: the visible reattach decides the construct outside the capture
/// exclusion and the boundary exclusion.
#[tokio::test]
async fn collect_reattach_data_decides_the_construct_outside_both_exclusions() {
    let mgr = Arc::new(Mutex::new(SessionManager::new()));
    let (old_tx, _old_rx) = mpsc::channel::<PtyOutputChunk>(16);
    let target: SharedOutputTarget = Arc::new(StdMutex::new(PaneOutputTarget::Connected(old_tx)));
    let session_id;
    let output_capture;
    {
        let mut m = mgr.lock().await;
        session_id = m.create_session("default".to_string());
        let wid = m.create_window(session_id, "shell".to_string()).unwrap();
        let pane = make_test_pane_with_target(1, target);
        pane.scrollback.lock().unwrap().write(b"abc\x1b(");
        output_capture = pane.output_capture.clone();
        m.get_session_mut(session_id)
            .unwrap()
            .windows
            .get_mut(&wid)
            .unwrap()
            .add_pane(pane);
    }
    let probe = output_capture.probe_decider_exclusions();
    let (new_tx, _new_rx) = mpsc::channel::<PtyOutputChunk>(256);
    let (title_tx, _title_rx) = mpsc::channel::<(u32, String)>(16);
    let (kick_tx, _kick_rx) = oneshot::channel::<()>();
    let data =
        collect_reattach_data(&mgr, session_id, &new_tx, &title_tx, kick_tx, true, 10_000).await;
    let (calls, free) = probe.finish();
    assert_eq!(data.len(), 1);
    assert!(calls >= 1, "the decider must run on the reattach path");
    assert!(
        free,
        "the decider must run with neither the capture exclusion nor the boundary exclusion held"
    );
}

/// mux-alt-screen-osc8-restore TS-2 (AC-1): the reattach route restores every
/// link of an alternate-screen pane.
#[tokio::test]
async fn collect_reattach_data_restores_alt_screen_links() {
    use crate::mux::session::pane::link_shadow::oracle;

    let mgr = Arc::new(tokio::sync::Mutex::new(SessionManager::new()));
    let (new_tx, _new_rx) = mpsc::channel::<PtyOutputChunk>(16);
    let (title_tx, _title_rx) = mpsc::channel(16);
    let (kick_tx, _kick_rx) = tokio::sync::oneshot::channel();
    let target: SharedOutputTarget = Arc::new(StdMutex::new(PaneOutputTarget::Connected(
        mpsc::channel(16).0,
    )));
    let session_id = {
        let mut m = mgr.lock().await;
        let sid = m.create_session("default".to_string());
        let wid = m.create_window(sid, "shell".to_string()).unwrap();
        let pane = make_test_pane_with_target(1, target);
        pane.shadow_parser
            .lock()
            .unwrap()
            .process(oracle::ROUTE_FIXTURE);
        m.get_session_mut(sid)
            .unwrap()
            .windows
            .get_mut(&wid)
            .unwrap()
            .add_pane(pane);
        sid
    };

    let data =
        collect_reattach_data(&mgr, session_id, &new_tx, &title_tx, kick_tx, true, 10_000).await;

    let (_, snapshot, segments) = &data[0];
    let payload = crate::mux::session::pane::encode_snapshot_segments(snapshot, segments);
    assert_eq!(
        oracle::linked_cells_of_payload(&payload),
        oracle::route_fixture_cells()
    );
}

/// mux-alt-screen-osc8-restore AC-1: the other reattach dump
/// (`build_shadow_parser_snapshot`) restores the links too.
#[test]
fn build_shadow_parser_snapshot_restores_alt_screen_links() {
    use crate::mux::session::pane::link_shadow::oracle;

    let parser: SharedShadowParser = Arc::new(StdMutex::new(new_shadow_parser(24, 80)));
    parser.lock().unwrap().process(oracle::ROUTE_FIXTURE);

    let (snapshot, segments) = build_shadow_parser_snapshot(&parser, b"", &[]);

    let payload = crate::mux::session::pane::encode_snapshot_segments(&snapshot, &segments);
    assert_eq!(
        oracle::linked_cells_of_payload(&payload),
        oracle::route_fixture_cells()
    );
}

// ── mux-alt-screen-input-mode-restore: reattach ────────────────────────────

/// TS-2 (AC-1): the dump of `collect_reattach_data`.
#[tokio::test]
async fn collect_reattach_data_restores_alt_screen_input_modes() {
    use crate::mux::session::pane::link_shadow::oracle;

    let mgr = Arc::new(Mutex::new(SessionManager::new()));
    let (new_tx, _new_rx) = mpsc::channel::<PtyOutputChunk>(16);
    let (title_tx, _title_rx) = mpsc::channel(16);
    let (kick_tx, _kick_rx) = tokio::sync::oneshot::channel();
    let target: SharedOutputTarget = Arc::new(StdMutex::new(PaneOutputTarget::Connected(
        mpsc::channel(16).0,
    )));
    let session_id = {
        let mut m = mgr.lock().await;
        let sid = m.create_session("default".to_string());
        let wid = m.create_window(sid, "shell".to_string()).unwrap();
        let pane = make_test_pane_with_target(1, target);
        pane.shadow_parser
            .lock()
            .unwrap()
            .process(oracle::INPUT_MODE_FIXTURE);
        m.get_session_mut(sid)
            .unwrap()
            .windows
            .get_mut(&wid)
            .unwrap()
            .add_pane(pane);
        sid
    };

    let data =
        collect_reattach_data(&mgr, session_id, &new_tx, &title_tx, kick_tx, true, 10_000).await;

    let (_, snapshot, segments) = &data[0];
    let payload = crate::mux::session::pane::encode_snapshot_segments(snapshot, segments);
    assert_eq!(
        oracle::ModeClient::new().replay(&payload),
        oracle::FIXTURE_INPUT_MODES
    );
}

/// TS-2 (AC-1): the dump of `build_shadow_parser_snapshot`.
#[test]
fn build_shadow_parser_snapshot_restores_alt_screen_input_modes() {
    use crate::mux::session::pane::link_shadow::oracle;

    let parser: SharedShadowParser = Arc::new(StdMutex::new(new_shadow_parser(24, 80)));
    parser.lock().unwrap().process(oracle::INPUT_MODE_FIXTURE);

    let (snapshot, segments) = build_shadow_parser_snapshot(&parser, b"", &[]);

    let payload = crate::mux::session::pane::encode_snapshot_segments(&snapshot, &segments);
    assert_eq!(
        oracle::ModeClient::new().replay(&payload),
        oracle::FIXTURE_INPUT_MODES
    );
}
