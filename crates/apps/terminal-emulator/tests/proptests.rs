//! Fixed-seed property tests for chunk invariance, fuzz safety, patches,
//! scrollback invariants, paste sanitization, and title bounds.

#![expect(
    clippy::expect_used,
    reason = "integration tests construct fixed valid fixtures with expect"
)]

mod support;

const ESC: char = '\x1b';

use std::time::Duration;

use lattice_input_events::{KeyName, MouseAction, MouseButton};
use lattice_terminal_emulator::{
    Emulator, KeyAction, KeyRequest, MAX_SCROLLBACK_PAGE, MAX_SCROLLBACK_ROWS, MAX_TITLE_BYTES,
    Modifiers, MouseRequest, Publication,
};
use lattice_terminal_grid::{apply_patch, encode_snapshot};
use proptest::prelude::*;
use proptest::test_runner::RngSeed;
use support::observe;

fn fixed_cases(cases: u32) -> ProptestConfig {
    ProptestConfig {
        cases,
        rng_seed: RngSeed::Fixed(0x5eed_0000_0000_00e9),
        ..ProptestConfig::default()
    }
}

fn tui_like_script() -> Vec<u8> {
    let mut bytes = Vec::new();
    for i in 0..20 {
        bytes.extend(format!("\x1b[3{}mrow {i}\x1b[0m\r\n", i % 8).as_bytes());
    }
    bytes.extend(b"\x1b[?1049h\x1b[?25l\x1b[2;5r\x1b[1;1H\x1b[7mstatus\x1b[0m\x1b[?1049l");
    bytes.extend(b"\x1b[H\x1b[2J\x1b[3J$ cmd\r\nOK\r\n");
    bytes
}

fn paste_has_forbidden(text: &str) -> bool {
    text.chars().any(|scalar| {
        matches!(
            scalar,
            '\u{0000}'..='\u{0008}'
                | '\u{000b}'..='\u{001f}'
                | '\u{007f}' | '\u{0080}'..='\u{009f}'
        )
    })
}

fn title_has_forbidden(title: &str) -> bool {
    title.chars().any(|scalar| {
        matches!(
            scalar,
            '\u{0000}'..='\u{001f}' | '\u{007f}' | '\u{0080}'..='\u{009f}'
        )
    })
}

proptest! {
    #![proptest_config(fixed_cases(64))]

    #[test]
    fn arbitrary_bytes_never_panic(
        cols in 1_u32..=16,
        rows in 1_u32..=8,
        bytes in prop::collection::vec(any::<u8>(), 0..1024),
    ) {
        let mut emulator = Emulator::new(cols, rows).expect("valid size");
        for (index, chunk) in bytes.chunks(7).enumerate() {
            let millis = u64::try_from(index).unwrap_or(0).saturating_mul(3);
            let now = Duration::from_millis(millis);
            emulator.feed(chunk, now).expect("feed");
            let snapshot = emulator.snapshot().expect("snapshot");
            prop_assert!(snapshot.size().cols() == cols);
            prop_assert!(snapshot.size().rows() == rows);
            let _outcome = emulator.publication(now).expect("publication");
            let meta = emulator.scrollback_meta();
            let _page = emulator.scrollback_before(meta.epoch(), u64::MAX, 16);
            let _replies = emulator.take_replies();
        }
        let _ = emulator.publication(Duration::from_secs(10_000)).expect("final publication");
        let _key = emulator.encode_key(&KeyRequest::new(
            KeyName::Character("x".into()),
            KeyAction::Press,
            Modifiers::new(false, true, false, false),
        ));
        let _paste = emulator.encode_paste("a\r\nb\x1b");
        let _mouse = emulator.encode_mouse(&MouseRequest::new(
            MouseAction::Press,
            MouseButton::Left,
            1,
            1,
            Modifiers::default(),
        ));
    }

    #[test]
    fn chunk_split_invariance_prop(
        bytes in prop::collection::vec(any::<u8>(), 0..512),
        splits in prop::collection::vec(any::<u8>(), 0..16),
    ) {
        let mut whole = Emulator::new(9, 3).expect("valid size");
        whole.feed(&bytes, Duration::ZERO).expect("feed whole");
        let expected = observe(&mut whole);

        let mut split_emu = Emulator::new(9, 3).expect("valid size");
        let mut offset = 0_usize;
        let mut index = 0_usize;
        while offset < bytes.len() {
            let step = splits
                .get(index)
                .map_or(3_usize, |value| usize::from(*value).saturating_add(1));
            index = index.saturating_add(1);
            let end = offset.saturating_add(step).min(bytes.len());
            let chunk = bytes.get(offset..end).expect("slice bounds");
            split_emu.feed(chunk, Duration::ZERO).expect("feed chunk");
            offset = end;
        }
        prop_assert_eq!(observe(&mut split_emu), expected);
    }

    #[test]
    fn publication_patch_oracle_prop(
        bytes in prop::collection::vec(any::<u8>(), 0..512),
        cols in 1_u32..=12,
        rows in 1_u32..=6,
    ) {
        let mut emulator = Emulator::new(cols, rows).expect("valid size");
        let mut previous = emulator.snapshot().expect("snapshot");
        let mut now_ms = 0_u64;
        for chunk in bytes.chunks(13) {
            emulator
                .feed(chunk, Duration::from_millis(now_ms))
                .expect("feed");
            now_ms = now_ms.saturating_add(41);
            let outcome = emulator
                .publication(Duration::from_millis(now_ms))
                .expect("publication");
            apply_outcome(&mut emulator, &mut previous, outcome);
        }
        let outcome = emulator
            .publication(Duration::from_secs(1_000_000))
            .expect("final publication");
        prop_assert!(!is_held(&outcome));
        apply_outcome(&mut emulator, &mut previous, outcome);
    }

    #[test]
    fn scrollback_meta_and_page_invariants_prop(
        actions in prop::collection::vec(action_strategy(), 0..40),
        limit in 1_u32..=64,
        before in any::<u64>(),
    ) {
        let mut emulator = Emulator::new(8, 2).expect("valid size");
        for action in actions {
            emulator.feed(&action, Duration::ZERO).expect("feed action");
        }
        let meta = emulator.scrollback_meta();
        prop_assert!(meta.oldest_seq() <= meta.next_seq());
        let retained = meta.next_seq().saturating_sub(meta.oldest_seq());
        prop_assert!(retained <= MAX_SCROLLBACK_ROWS as u64);
        let page = emulator
            .scrollback_before(meta.epoch(), before, limit)
            .expect("valid query");
        let rows = page.rows();
        prop_assert!(rows.len() <= usize::try_from(limit).expect("limit fits"));
        prop_assert!(rows.len() <= MAX_SCROLLBACK_PAGE);
        for pair in rows.windows(2) {
            let left = pair.first().expect("pair left");
            let right = pair.get(1).expect("pair right");
            prop_assert_eq!(right.seq(), left.seq().saturating_add(1));
        }
        if let Some(first) = rows.first() {
            prop_assert!(first.seq() >= meta.oldest_seq());
            prop_assert_eq!(page.has_more(), first.seq() > meta.oldest_seq());
        }
        if let Some(last) = rows.last() {
            prop_assert!(last.seq() < before.min(meta.next_seq()));
        }
        let stale = emulator.scrollback_before(meta.epoch().saturating_add(1), before, limit);
        prop_assert_eq!(stale, Err(lattice_terminal_emulator::EmulatorError::BadEpoch));
    }

    #[test]
    fn paste_and_title_invariants_prop(
        text in ".*",
        title_bytes in prop::collection::vec(any::<u8>(), 0..2048),
    ) {
        let mut emulator = Emulator::new(4, 1).expect("valid size");
        if let Ok(encoded) = emulator.encode_paste(&text) {
            let decoded = String::from_utf8(encoded).expect("paste stays UTF-8");
            prop_assert!(!paste_has_forbidden(&decoded));
            prop_assert!(!decoded.contains('\r'));
            prop_assert!(!decoded.contains(ESC));
        }
        let mut osc = b"\x1b]2;".to_vec();
        osc.extend_from_slice(&title_bytes);
        osc.push(0x07);
        emulator.feed(&osc, Duration::ZERO).expect("title osc");
        let title = emulator.title();
        prop_assert!(title.len() <= MAX_TITLE_BYTES);
        prop_assert!(!title_has_forbidden(title));
    }

    #[test]
    fn tui_script_chunks_and_patch_oracle(bytes in prop::collection::vec(any::<u8>(), 0..64)) {
        let script = tui_like_script();
        let mut whole = Emulator::new(14, 5).expect("valid size");
        whole.feed(&script, Duration::ZERO).expect("whole feed");
        let expected = observe(&mut whole);
        let nonempty = !expected.snapshot.is_empty();
        let mut split = Emulator::new(14, 5).expect("valid size");
        for chunk in script.chunks(1 + usize::from(bytes.first().copied().unwrap_or(0) % 11)) {
            split.feed(chunk, Duration::ZERO).expect("split feed");
        }
        prop_assert_eq!(observe(&mut split), expected);
        prop_assert!(nonempty);
    }
}

fn action_strategy() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        prop::collection::vec(any::<u8>(), 0..24).prop_map(|mut bytes| {
            bytes.extend_from_slice(b"\r\n");
            bytes
        }),
        Just(b"\x1b[3J".to_vec()),
        Just(b"\x1b[?1049h".to_vec()),
        Just(b"\x1b[?1049l".to_vec()),
    ]
}

fn is_held(outcome: &Publication) -> bool {
    matches!(outcome, Publication::Held { .. })
}

fn apply_outcome(
    emulator: &mut Emulator,
    previous: &mut lattice_terminal_grid::Snapshot,
    outcome: Publication,
) {
    match outcome {
        Publication::Patch(patch) => {
            let current = emulator.snapshot().expect("snapshot");
            let applied = apply_patch(previous, &patch).expect("patch applies");
            assert_eq!(encode_snapshot(&applied), encode_snapshot(&current));
            *previous = current;
        }
        Publication::Unchanged => {
            assert_eq!(emulator.snapshot().expect("snapshot"), *previous);
        }
        Publication::Held { .. } => {}
    }
}
