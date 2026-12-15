//! Bounded scrollback ring, epoch, and page query tests.

#![expect(
    clippy::expect_used,
    reason = "integration tests construct fixed valid fixtures with expect"
)]

use std::time::Duration;

use lattice_terminal_emulator::{Emulator, MAX_SCROLLBACK_PAGE, MAX_SCROLLBACK_ROWS};
use lattice_terminal_grid::Color;

fn emu(cols: u32, rows: u32) -> Emulator {
    Emulator::new(cols, rows).expect("valid emulator size")
}

fn feed(emulator: &mut Emulator, bytes: &[u8]) {
    emulator
        .feed(bytes, Duration::ZERO)
        .expect("fixed fixture bytes parse");
}

fn page_texts(emulator: &Emulator, epoch: u64, before: u64, limit: u32) -> Vec<String> {
    emulator
        .scrollback_before(epoch, before, limit)
        .expect("valid query")
        .rows()
        .iter()
        .map(|row| row.row().runs().iter().map(|run| run.text()).collect())
        .collect()
}

#[test]
fn initial_scrollback_meta_is_empty() {
    let e = emu(8, 2);
    let meta = e.scrollback_meta();
    assert_eq!(
        (meta.epoch(), meta.oldest_seq(), meta.next_seq()),
        (0, 0, 0)
    );
    let page = e.scrollback_before(0, 0, 1).expect("valid query");
    assert!(page.rows().is_empty());
    assert!(!page.has_more());
}

#[test]
fn rows_assign_sequences_and_pages_walk_ascending() {
    let mut e = emu(8, 1);
    feed(&mut e, b"0\r\n1\r\n2\r\n3\r\n4\r\n5");
    let meta = e.scrollback_meta();
    assert_eq!(
        (meta.epoch(), meta.oldest_seq(), meta.next_seq()),
        (0, 0, 5)
    );

    let first = e.scrollback_before(0, meta.next_seq(), 2).expect("page");
    let seqs: Vec<u64> = first.rows().iter().map(|row| row.seq()).collect();
    assert_eq!(seqs, vec![3, 4]);
    assert!(first.has_more());
    assert_eq!(page_texts(&e, 0, 5, 2), vec!["3", "4"]);

    let second = e.scrollback_before(0, 3, 2).expect("older page");
    let seqs: Vec<u64> = second.rows().iter().map(|row| row.seq()).collect();
    assert_eq!(seqs, vec![1, 2]);
    assert!(second.has_more());

    let third = e.scrollback_before(0, 1, 2).expect("oldest page");
    assert_eq!(third.rows().len(), 1);
    assert_eq!(third.rows().first().expect("row").seq(), 0);
    assert!(!third.has_more());

    let empty = e.scrollback_before(0, 0, 2).expect("empty page");
    assert!(empty.rows().is_empty());
    assert!(!empty.has_more());
    assert_eq!(page_texts(&e, 0, 999, 2), vec!["3", "4"]);
}

#[test]
fn page_limit_bounds_and_stale_epoch_are_errors() {
    let mut e = emu(8, 1);
    feed(&mut e, b"a\r\nb");
    assert_eq!(
        e.scrollback_before(0, 2, 0).expect_err("zero limit").code(),
        "bad_request"
    );
    assert_eq!(
        e.scrollback_before(0, 2, 65)
            .expect_err("over page max")
            .code(),
        "bad_request"
    );
    assert_eq!(
        e.scrollback_before(1, 2, 1)
            .expect_err("stale epoch")
            .code(),
        "bad_epoch"
    );
    assert_eq!(MAX_SCROLLBACK_PAGE, 64);
}

#[test]
fn overflow_keeps_newest_contiguous_rows() {
    let mut e = emu(8, 1);
    let mut script = String::new();
    for i in 0..(MAX_SCROLLBACK_ROWS + 5) {
        script.push_str(&format!("{i}\r\n"));
    }
    feed(&mut e, script.as_bytes());
    let meta = e.scrollback_meta();
    assert_eq!(meta.oldest_seq(), 5);
    assert_eq!(meta.next_seq(), (MAX_SCROLLBACK_ROWS + 5) as u64);
    let page = e.scrollback_before(0, meta.next_seq(), 64).expect("page");
    assert_eq!(page.rows().len(), 64);
    assert_eq!(page.rows().first().expect("first").seq(), 9_941);
    assert_eq!(page.rows().last().expect("last").seq(), 10_004);
    assert_eq!(
        page.rows()
            .last()
            .expect("last")
            .row()
            .runs()
            .first()
            .expect("run")
            .text(),
        "10004"
    );
    assert!(page.has_more());
    let oldest = e.scrollback_before(0, 6, 1).expect("oldest retained");
    assert_eq!(oldest.rows().first().expect("row").seq(), 5);
    assert_eq!(
        oldest
            .rows()
            .first()
            .expect("row")
            .row()
            .runs()
            .first()
            .expect("run")
            .text(),
        "5"
    );
    assert!(!oldest.has_more());
}

#[test]
fn alternate_screen_rows_never_enter_scrollback() {
    let mut e = emu(6, 2);
    feed(&mut e, b"a\r\nb\r\nc");
    let before = e.scrollback_meta();
    assert_eq!(before.next_seq(), 1);
    feed(&mut e, b"\x1b[?1049h");
    for i in 0..10 {
        feed(&mut e, format!("alt{i}\r\n").as_bytes());
    }
    assert_eq!(e.scrollback_meta(), before);
    feed(&mut e, b"\x1b[?1049l");
    assert_eq!(e.scrollback_meta(), before);
    assert_eq!(page_texts(&e, 0, before.next_seq(), 4), vec!["a"]);
}

#[test]
fn erase_saved_clears_ring_and_increments_epoch() {
    let mut e = emu(4, 1);
    feed(&mut e, b"1\r\n2\r\n3");
    feed(&mut e, b"\x1b[3J");
    let meta = e.scrollback_meta();
    assert_eq!(
        (meta.epoch(), meta.oldest_seq(), meta.next_seq()),
        (1, 2, 2)
    );
    assert_eq!(
        e.scrollback_before(0, 2, 1).expect_err("stale").code(),
        "bad_epoch"
    );
    let page = e.scrollback_before(1, 2, 64).expect("new epoch empty");
    assert!(page.rows().is_empty());
    assert!(!page.has_more());
    feed(&mut e, b"4\r\n5");
    let meta = e.scrollback_meta();
    assert_eq!(
        (meta.epoch(), meta.oldest_seq(), meta.next_seq()),
        (1, 2, 3)
    );
    let page = e.scrollback_before(1, 3, 1).expect("new row");
    assert_eq!(page.rows().first().expect("row").seq(), 2);
    assert_eq!(
        page.rows()
            .first()
            .expect("row")
            .row()
            .runs()
            .first()
            .expect("run")
            .text(),
        "34"
    );
}

#[test]
fn e3j_inside_alternate_screen_leaves_ring_and_epoch_unchanged() {
    let mut e = emu(4, 1);
    feed(&mut e, b"1\r\n2");
    let before = e.scrollback_meta();
    feed(&mut e, b"\x1b[?1049h\x1b[3J\x1b[?1049l");
    assert_eq!(e.scrollback_meta(), before);
    assert_eq!(page_texts(&e, 0, before.next_seq(), 2), vec!["1"]);
}

#[test]
fn scrollback_rows_keep_canonical_styles() {
    let mut e = emu(10, 1);
    feed(&mut e, b"\x1b[31mhi\x1b[0m\r\n");
    let page = e.scrollback_before(0, 1, 1).expect("page");
    let run = page
        .rows()
        .first()
        .expect("row")
        .row()
        .runs()
        .first()
        .expect("run");
    assert_eq!(run.text(), "hi");
    assert_eq!(run.fg(), Color::Palette(1));
}

#[test]
fn maximum_page_returns_sixty_four_rows_with_flag() {
    let mut e = emu(4, 1);
    let mut script = String::new();
    for _ in 0..70 {
        script.push_str("x\r\n");
    }
    feed(&mut e, script.as_bytes());
    let page = e.scrollback_before(0, 70, 64).expect("page");
    assert_eq!(page.rows().len(), 64);
    assert_eq!(page.rows().first().expect("first").seq(), 6);
    assert!(page.has_more());
    let rest = e.scrollback_before(0, 6, 64).expect("rest");
    assert_eq!(rest.rows().len(), 6);
    assert!(!rest.has_more());
}
