//! Properties of anchors, copied text, and the cache bound.

use lattice_input_events::{MouseAction, MouseButton};
use lattice_terminal_grid::Row;
use proptest::prelude::*;

use super::lab::Lab;
use crate::query_wire::PageRow;
use crate::viewer::cache::{Cache, MAX_CACHED_ROWS};

/// Words of narrow, wide, and blank clusters.
fn text() -> impl Strategy<Value = String> {
    let cluster = prop_oneof![
        4 => Just("a"),
        2 => Just(" "),
        2 => Just("\u{6f22}"),
        1 => Just("e\u{301}"),
    ];
    proptest::collection::vec(cluster, 1..40).prop_map(|parts| parts.concat())
}

/// Whether a real blank fills a last column that a wide cluster follows. A
/// canonical row cannot tell it from the gap of an early wrap.
fn blank_reads_as_wrap_gap(line: &str, cols: u32) -> bool {
    let clusters = lattice_view_tree::cells(line).expect("clusters");
    let mut col = 0;
    let mut previous = "";
    for cell in clusters {
        let width = u32::from(cell.width());
        if col + width > cols {
            if col == cols && previous == " " && width == 2 {
                return true;
            }
            col = 0;
        }
        col += width;
        previous = cell.text();
    }
    false
}

proptest! {
    /// TV-20: new output never changes which rows are selected.
    #[test]
    fn anchors_keep_their_text_under_new_output(
        line in 0_u32..6,
        more in proptest::collection::vec(1_u32..9, 1..6),
    ) {
        let mut lab = Lab::numbered(20, 6, 6);
        lab.drag((0, line), (19, line));
        for count in more {
            lab.out(&"\r\nnext".repeat(count as usize));
            lab.copy();
            lab.answer();
        }
        let want = format!("l{line}");
        prop_assert!(lab.writes.iter().all(|text| *text == want), "{:?}", lab.writes);
        prop_assert!(!lab.writes.is_empty());
    }

    /// TV-23, TV-30: a wrapped logical line is copied as it was printed.
    #[test]
    fn wrapped_and_wide_rows_copy_as_printed(line in text(), cols in 4_u32..12) {
        prop_assume!(!blank_reads_as_wrap_gap(&format!("{line}|"), cols));
        let mut lab = Lab::new(cols, 48);
        lab.out(&format!("{line}|"));
        lab.drag((0, 0), (cols - 1, 47));
        lab.copy();
        let want = format!("{line}|");
        prop_assert_eq!(lab.writes.len(), 1);
        prop_assert_eq!(lab.writes[0].trim_end_matches('\n'), want.as_str());
    }

    /// TV-18: the cache stays bounded and keeps the rows nearest the view.
    #[test]
    fn the_cache_is_bounded_and_keeps_the_shown_rows(
        pages in proptest::collection::vec((0_u64..8000, 1_u64..600), 1..20),
        top in 0_u64..8000,
    ) {
        let shown = top..top + 24;
        let mut cache = Cache::default();
        let mut shown_seen = std::collections::BTreeSet::new();
        for (start, len) in pages {
            shown_seen.extend((start..start + len).filter(|seq| shown.contains(seq)));
            let page = (start..start + len)
                .map(|seq| PageRow { seq, row: Row::blank(), wrapped: false })
                .collect();
            cache.insert(page, shown.clone());
            prop_assert!(cache.len() <= MAX_CACHED_ROWS);
        }
        for seq in shown_seen {
            prop_assert!(cache.get(seq).is_some());
        }
    }
}

proptest! {
    /// TV-39, TV-41, TV-24: clicks, drags, and drag wheels anywhere keep a
    /// valid tree and a copy within the limit.
    #[test]
    fn multi_press_and_drag_wheel_stay_valid(
        line in text(),
        steps in proptest::collection::vec((0_u8..4, 0_u32..14, 0_u32..5), 1..24),
    ) {
        let mut lab = Lab::new(12, 4);
        lab.out(&vec![line; 8].join("\r\n"));
        let left = MouseButton::Left;
        for (step, col, row) in steps {
            let at = (col, row);
            match step {
                0 => lab.multi(2 + col % 2, at),
                1 => drop(lab.mouse(MouseAction::Motion, left, at, false)),
                2 => drop(lab.mouse(MouseAction::Wheel, MouseButton::WheelUp, at, false)),
                _ => lab.release(at),
            }
            lab.answer();
            lab.copy();
            lab.answer();
            lab.view();
        }
    }
}

#[test]
fn a_selection_larger_than_the_cache_is_still_copied() {
    let mut lab = Lab::new(10, 4);
    lab.out(&vec!["y"; 3000].join("\r\n"));
    lab.drag((0, 0), (0, 3));
    lab.key(lattice_input_events::KeyName::Home, super::lab::SHIFT);
    lab.answer();
    let press = lattice_input_events::MouseAction::Press;
    lab.mouse(press, MouseButton::Left, (0, 0), true);
    lab.copy();
    lab.answer();
    assert_eq!(lab.writes, [vec!["y"; 2997].join("\n")]);
}
