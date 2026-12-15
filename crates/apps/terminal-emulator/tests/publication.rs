//! Publication, synchronized update hold, patch oracle, and resize tests.

#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "integration tests construct fixed valid fixtures with expect"
)]

use std::time::Duration;

use lattice_terminal_emulator::{Emulator, Publication};
use lattice_terminal_grid::{GridOp, Snapshot, apply_patch, encode_snapshot};

fn emu(cols: u32, rows: u32) -> Emulator {
    Emulator::new(cols, rows).expect("valid emulator size")
}

fn feed(emulator: &mut Emulator, bytes: &[u8], now: Duration) {
    emulator
        .feed(bytes, now)
        .expect("fixed fixture bytes parse");
}

fn row_texts(snapshot: &Snapshot) -> Vec<String> {
    snapshot
        .rows()
        .iter()
        .map(|row| row.runs().iter().map(|run| run.text()).collect())
        .collect()
}

fn expect_patch(
    emulator: &mut Emulator,
    previous: &Snapshot,
    now: Duration,
) -> lattice_terminal_grid::GridPatch {
    match emulator.publication(now).expect("publication") {
        Publication::Patch(patch) => {
            let current = emulator.snapshot().expect("snapshot");
            let applied = apply_patch(previous, &patch).expect("patch applies");
            assert_eq!(applied, current);
            assert_eq!(encode_snapshot(&applied), encode_snapshot(&current));
            patch
        }
        other => panic!("expected patch, got {other:?}"),
    }
}

#[test]
fn publication_emits_patch_then_unchanged() {
    let mut e = emu(8, 3);
    let mut last = e.snapshot().expect("snapshot");
    assert_eq!(
        e.publication(Duration::ZERO).expect("publish"),
        Publication::Unchanged
    );
    feed(&mut e, b"hi", Duration::ZERO);
    let patch = expect_patch(&mut e, &last, Duration::ZERO);
    assert!(!patch.ops().is_empty());
    last = e.snapshot().expect("snapshot");
    assert_eq!(
        e.publication(Duration::from_millis(1)).expect("publish"),
        Publication::Unchanged
    );
    feed(&mut e, b"\r\nok", Duration::from_millis(2));
    expect_patch(&mut e, &last, Duration::from_millis(2));
}

#[test]
fn resize_publication_uses_sole_replace() {
    let mut e = emu(6, 2);
    feed(&mut e, b"ab", Duration::ZERO);
    let mut last = e.snapshot().expect("snapshot");
    let _ = expect_patch(&mut e, &last, Duration::ZERO);
    last = e.snapshot().expect("snapshot");
    e.resize(4, 3).expect("valid resize");
    let patch = expect_patch(&mut e, &last, Duration::ZERO);
    assert_eq!(patch.ops().len(), 1);
    assert!(matches!(patch.ops().first(), Some(GridOp::Replace(_))));
    let current = e.snapshot().expect("snapshot");
    assert_eq!((current.size().cols(), current.size().rows()), (4, 3));
    assert_eq!(
        e.publication(Duration::ZERO).expect("publish"),
        Publication::Unchanged
    );
}

#[test]
fn equal_resize_is_noop_and_pending_force_replace_survives() {
    let mut e = emu(4, 2);
    feed(&mut e, b"abc", Duration::ZERO);
    let before = e.snapshot().expect("snapshot");
    e.resize(4, 2).expect("equal resize");
    assert_eq!(e.snapshot().expect("snapshot"), before);
    let mut last = before.clone();
    let _ = expect_patch(&mut e, &last, Duration::ZERO);
    last = e.snapshot().expect("snapshot");
    e.resize(4, 1).expect("shrink rows");
    e.resize(4, 2).expect("grow rows back");
    assert_eq!(e.snapshot().expect("snapshot"), last);
    assert_eq!(
        e.publication(Duration::ZERO).expect("publish"),
        Publication::Unchanged
    );
    feed(&mut e, b"d", Duration::ZERO);
    let patch = expect_patch(&mut e, &last, Duration::ZERO);
    assert!(matches!(patch.ops(), [GridOp::Replace(_)]));
}

#[test]
fn synchronized_update_holds_until_close_or_deadline() {
    let mut e = emu(5, 1);
    let initial = e.snapshot().expect("snapshot");
    feed(&mut e, b"\x1b[?2026ha", Duration::from_millis(10));
    assert!(e.sync_update_open());
    match e
        .publication(Duration::from_millis(10))
        .expect("publication")
    {
        Publication::Held { deadline } => {
            assert_eq!(deadline, Duration::from_millis(110));
        }
        other => panic!("expected hold, got {other:?}"),
    }
    feed(&mut e, b"b", Duration::from_millis(50));
    feed(&mut e, b"\x1b[?2026h", Duration::from_millis(60));
    match e
        .publication(Duration::from_millis(109))
        .expect("publication")
    {
        Publication::Held { deadline } => {
            assert_eq!(deadline, Duration::from_millis(110));
        }
        other => panic!("expected hold, got {other:?}"),
    }
    let patch = expect_patch(&mut e, &initial, Duration::from_millis(110));
    assert!(!patch.ops().is_empty());
    assert!(!e.sync_update_open());
    assert_eq!(
        e.publication(Duration::from_millis(111))
            .expect("publication"),
        Publication::Unchanged
    );
}

#[test]
fn synchronized_update_close_publishes_immediately() {
    let mut e = emu(5, 1);
    let initial = e.snapshot().expect("snapshot");
    feed(&mut e, b"\x1b[?2026hopen", Duration::ZERO);
    assert!(matches!(
        e.publication(Duration::from_millis(0)).expect("held"),
        Publication::Held { .. }
    ));
    feed(&mut e, b"\x1b[?2026l", Duration::from_millis(5));
    assert!(!e.sync_update_open());
    let _ = expect_patch(&mut e, &initial, Duration::from_millis(5));
}

#[test]
fn synchronized_update_split_across_chunks_holds() {
    let mut e = emu(5, 1);
    let initial = e.snapshot().expect("snapshot");
    feed(&mut e, b"x\x1b[?20", Duration::ZERO);
    feed(&mut e, b"26h", Duration::ZERO);
    assert!(e.sync_update_open());
    feed(&mut e, b"y", Duration::from_millis(20));
    feed(&mut e, b"\x1b[?2026", Duration::from_millis(30));
    feed(&mut e, b"l", Duration::from_millis(30));
    assert!(!e.sync_update_open());
    let patch = expect_patch(&mut e, &initial, Duration::from_millis(30));
    assert!(!patch.ops().is_empty());
}

#[test]
fn sync_update_can_reopen_after_expiry() {
    let mut e = emu(5, 1);
    let initial = e.snapshot().expect("snapshot");
    feed(&mut e, b"\x1b[?2026ha", Duration::ZERO);
    let _ = expect_patch(&mut e, &initial, Duration::from_millis(100));
    let last = e.snapshot().expect("snapshot");
    feed(&mut e, b"\x1b[?2026hb", Duration::from_millis(200));
    match e
        .publication(Duration::from_millis(250))
        .expect("held again")
    {
        Publication::Held { deadline } => {
            assert_eq!(deadline, Duration::from_millis(300));
        }
        other => panic!("expected hold, got {other:?}"),
    }
    let _ = expect_patch(&mut e, &last, Duration::from_millis(300));
}

#[test]
fn resize_rejects_out_of_bounds_without_changes() {
    let mut e = emu(4, 2);
    feed(&mut e, b"a", Duration::ZERO);
    let before = e.snapshot().expect("snapshot");
    for (cols, rows) in [(0, 2), (257, 2), (4, 0), (4, 97)] {
        let error = e.resize(cols, rows).expect_err("bad size");
        assert_eq!(error.code(), "bad_size");
        assert_eq!(e.snapshot().expect("snapshot"), before);
    }
    assert_eq!(Emulator::new(0, 1).expect_err("zero").code(), "bad_size");
    assert_eq!(Emulator::new(257, 1).expect_err("wide").code(), "bad_size");
    assert_eq!(Emulator::new(1, 97).expect_err("tall").code(), "bad_size");
}

#[test]
fn resize_rows_shrink_pushes_top_and_grow_adds_bottom() {
    let mut e = emu(5, 3);
    feed(&mut e, b"1\r\n2\r\n3", Duration::ZERO);
    e.resize(5, 2).expect("shrink rows");
    assert_eq!(row_texts(&e.snapshot().expect("snapshot")), vec!["2", "3"]);
    assert_eq!(e.scrollback_meta().next_seq(), 1);
    let page = e.scrollback_before(0, 1, 8).expect("scrollback");
    assert_eq!(
        page.rows()
            .first()
            .expect("row")
            .row()
            .runs()
            .first()
            .expect("run")
            .text(),
        "1"
    );
    let cursor = e.snapshot().expect("snapshot").cursor();
    assert_eq!((cursor.row(), cursor.col()), (1, 1));
    e.resize(5, 4).expect("grow rows");
    assert_eq!(
        row_texts(&e.snapshot().expect("snapshot")),
        vec!["2", "3", "", ""]
    );
    assert_eq!(e.scrollback_meta().next_seq(), 1);
    let cursor = e.snapshot().expect("snapshot").cursor();
    assert_eq!((cursor.row(), cursor.col()), (1, 1));
}

#[test]
fn resize_columns_truncates_cleans_wide_and_pads() {
    let mut e = emu(4, 1);
    feed(&mut e, "a界".as_bytes(), Duration::ZERO);
    e.resize(2, 1).expect("truncate wide continuation");
    assert_eq!(row_texts(&e.snapshot().expect("snapshot")), vec!["a"]);
    e.resize(6, 1).expect("grow columns");
    assert_eq!(row_texts(&e.snapshot().expect("snapshot")), vec!["a"]);
    let cursor = e.snapshot().expect("snapshot").cursor();
    assert!(cursor.col() < 6);
}

#[test]
fn resize_while_alternate_screen_active_keeps_buffers() {
    let mut e = emu(5, 2);
    feed(&mut e, b"main", Duration::ZERO);
    feed(&mut e, b"\x1b[?1049halt", Duration::ZERO);
    e.resize(4, 3).expect("resize alt");
    assert_eq!(
        row_texts(&e.snapshot().expect("snapshot")),
        vec!["alt", "", ""]
    );
    feed(&mut e, b"\x1b[?1049l", Duration::ZERO);
    assert_eq!(
        row_texts(&e.snapshot().expect("snapshot")),
        vec!["main", "", ""]
    );
}

#[test]
fn take_patch_and_grid_dimensions() {
    let mut emulator = emu(8, 3);
    assert_eq!((emulator.cols(), emulator.rows()), (8, 3));
    assert_eq!(emulator.take_patch(Duration::ZERO).expect("take"), None);
    feed(&mut emulator, b"x", Duration::ZERO);
    let patch = emulator
        .take_patch(Duration::ZERO)
        .expect("take")
        .expect("changed patch");
    assert!(!patch.ops().is_empty());
    assert_eq!(
        emulator.take_patch(Duration::from_millis(1)).expect("take"),
        None
    );
}
