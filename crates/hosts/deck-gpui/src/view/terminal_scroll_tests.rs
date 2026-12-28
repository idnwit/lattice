use gpui::{Point, point, px};
use proptest::prelude::*;

use super::*;
use MouseButton::{WheelDown, WheelLeft, WheelRight, WheelUp};

/// Rows of 20 px and columns of 8 px.
const GRID: CellGrid = CellGrid {
    origin_x: 0.0,
    origin_y: 0.0,
    cell_w: 8.0,
    cell_h: 20.0,
    cols: 80,
    rows: 24,
};

fn pixels(x: f32, y: f32) -> ScrollDelta {
    ScrollDelta::Pixels(point(px(x), px(y)))
}

fn lines(x: f32, y: f32) -> ScrollDelta {
    ScrollDelta::Lines(Point { x, y })
}

/// A scroll in progress on one terminal.
#[derive(Default)]
struct Scroll {
    rest: ScrollRest,
    macos: bool,
}

impl Scroll {
    fn macos() -> Self {
        Self {
            macos: true,
            ..Self::default()
        }
    }

    fn phase(&mut self, delta: ScrollDelta, touch_phase: TouchPhase) -> Option<(MouseButton, u32)> {
        let event = ScrollEvent {
            delta,
            touch_phase,
            ..ScrollEvent::default()
        };
        self.rest.advance(&event, &GRID, self.macos)
    }

    fn by(&mut self, delta: ScrollDelta) -> Option<(MouseButton, u32)> {
        self.phase(delta, TouchPhase::Moved)
    }

    fn total(&mut self, delta: ScrollDelta, events: usize) -> u32 {
        let sent = (0..events).filter_map(|_| self.by(delta));
        sent.map(|(_, count)| count).sum()
    }
}

#[test]
fn vt_85_small_pixel_deltas_add_up_to_exact_rows() {
    for (case, delta, events, want) in [
        ("1px-down", pixels(0.0, -1.0), 100, 5),
        ("1px-up", pixels(0.0, 1.0), 99, 4),
        ("tenth-px", pixels(0.0, 0.1), 1000, 5),
        ("7px", pixels(0.0, 7.0), 20, 7),
        ("1px-columns", pixels(1.0, 0.0), 16, 2),
    ] {
        assert_eq!(Scroll::default().total(delta, events), want, "case={case}");
    }
}

#[test]
fn vt_86_the_fraction_carries_to_the_next_delta() {
    let mut scroll = Scroll::default();
    assert_eq!(scroll.by(pixels(0.0, 19.0)), None);
    assert_eq!(scroll.by(pixels(0.0, 30.0)), Some((WheelUp, 2)));
    assert_eq!(scroll.by(pixels(0.0, 10.0)), None);
    assert_eq!(scroll.by(pixels(0.0, 1.0)), Some((WheelUp, 1)));
}

#[test]
fn vt_84_only_the_larger_axis_counts_and_sets_the_direction() {
    for (case, delta, want) in [
        ("up", pixels(0.0, 20.0), Some((WheelUp, 1))),
        ("down", pixels(0.0, -20.0), Some((WheelDown, 1))),
        ("left", pixels(8.0, 0.0), Some((WheelLeft, 1))),
        ("right", pixels(-8.0, 0.0), Some((WheelRight, 1))),
        ("mostly-down", pixels(19.0, -20.0), Some((WheelDown, 1))),
        ("mostly-right", pixels(-41.0, 40.0), Some((WheelRight, 5))),
        ("tie", pixels(20.0, 20.0), Some((WheelUp, 1))),
    ] {
        assert_eq!(Scroll::default().by(delta), want, "case={case}");
    }
}

#[test]
fn vt_86_a_sideways_delta_keeps_the_vertical_fraction() {
    let mut scroll = Scroll::default();
    assert_eq!(scroll.by(pixels(0.0, 15.0)), None);
    assert_eq!(scroll.by(pixels(3.0, 2.0)), None);
    assert_eq!(scroll.by(pixels(0.0, 5.0)), Some((WheelUp, 1)));
    assert_eq!(scroll.by(pixels(5.0, 0.0)), Some((WheelLeft, 1)));
}

#[test]
fn vt_88_a_reversal_clears_the_fraction_of_its_axis_only() {
    let mut scroll = Scroll::default();
    assert_eq!(scroll.by(pixels(7.0, 0.0)), None);
    assert_eq!(scroll.by(pixels(0.0, 19.0)), None);
    assert_eq!(scroll.by(pixels(0.0, -19.0)), None);
    assert_eq!(scroll.by(pixels(0.0, -1.0)), Some((WheelDown, 1)));
    assert_eq!(scroll.by(pixels(1.0, 0.0)), Some((WheelLeft, 1)));
}

#[test]
fn vt_87_a_gesture_start_clears_both_fractions_then_counts() {
    for (case, start, vertical) in [
        ("no-delta", pixels(0.0, 0.0), None),
        ("small-delta", pixels(0.0, 1.0), Some((WheelUp, 1))),
    ] {
        let mut scroll = Scroll::default();
        assert_eq!(scroll.by(pixels(7.0, 0.0)), None, "case={case}");
        assert_eq!(scroll.by(pixels(0.0, 19.0)), None, "case={case}");
        assert_eq!(
            scroll.phase(start, TouchPhase::Started),
            None,
            "case={case}"
        );
        assert_eq!(scroll.by(pixels(0.0, 19.0)), vertical, "case={case}");
        assert_eq!(scroll.by(pixels(7.0, 0.0)), None, "case={case}");
    }
    let whole = Scroll::default().phase(pixels(0.0, 45.0), TouchPhase::Started);
    assert_eq!(whole, Some((WheelUp, 2)), "case=whole-rows");
}

#[test]
fn vt_87_the_end_of_a_gesture_keeps_the_fraction_for_momentum() {
    let mut scroll = Scroll::default();
    assert_eq!(scroll.phase(pixels(0.0, 19.0), TouchPhase::Ended), None);
    assert_eq!(scroll.by(pixels(0.0, 1.0)), Some((WheelUp, 1)));
}

#[test]
fn line_deltas_count_as_rows_except_on_macos() {
    for (case, delta, macos, want) in [
        ("linux-notch", lines(0.0, 3.0), false, Some((WheelUp, 3))),
        (
            "linux-shift",
            lines(-3.0, 0.0),
            false,
            Some((WheelRight, 3)),
        ),
        ("linux-tenth", lines(0.0, 0.1), false, None),
        ("macos-slow", lines(0.0, 0.1), true, Some((WheelUp, 3))),
        (
            "macos-slow-down",
            lines(0.0, -0.1),
            true,
            Some((WheelDown, 3)),
        ),
        ("macos-one", lines(0.0, 1.0), true, Some((WheelUp, 3))),
        ("macos-fast", lines(0.0, -4.0), true, Some((WheelDown, 12))),
        ("macos-shift", lines(0.1, 0.0), true, Some((WheelLeft, 3))),
        ("macos-still", lines(0.0, 0.0), true, None),
        ("macos-pixels", pixels(0.0, 20.0), true, Some((WheelUp, 1))),
    ] {
        let mut scroll = Scroll {
            macos,
            ..Scroll::default()
        };
        assert_eq!(scroll.by(delta), want, "case={case}");
    }
}

#[test]
fn fractional_lines_add_up() {
    assert_eq!(Scroll::default().total(lines(0.0, 0.1), 30), 3);
    assert_eq!(Scroll::default().total(lines(0.0, -0.375), 8), 3);
    assert_eq!(Scroll::macos().total(lines(0.0, 1.5), 2), 9);
}

#[test]
fn vt_92_vt_93_one_event_is_bounded_and_the_excess_is_dropped() {
    for (case, delta, want) in [
        ("rows", pixels(0.0, -10_010.0), (WheelDown, GRID.rows)),
        ("cols", pixels(10_004.0, 0.0), (WheelLeft, GRID.cols)),
        ("lines", lines(0.0, 1000.5), (WheelUp, GRID.rows)),
        ("largest", lines(0.0, f32::MAX), (WheelUp, GRID.rows)),
    ] {
        let mut scroll = Scroll::default();
        assert_eq!(scroll.by(delta), Some(want), "case={case}");
        let sign = if matches!(want.0, WheelDown) {
            -1.0
        } else {
            1.0
        };
        assert_eq!(scroll.by(pixels(0.0, sign)), None, "case={case}-later");
    }
    let mut scroll = Scroll::default();
    assert_eq!(scroll.by(pixels(0.0, 10_010.0)), Some((WheelUp, GRID.rows)));
    assert_eq!(
        scroll.by(pixels(0.0, 10.0)),
        Some((WheelUp, 1)),
        "case=fraction-kept"
    );
}

#[test]
fn vt_90_zero_and_non_finite_deltas_change_nothing() {
    let mut scroll = Scroll::default();
    assert_eq!(scroll.by(pixels(0.0, 19.0)), None);
    for (x, y) in [
        (0.0, 0.0),
        (f32::NAN, 1.0),
        (1.0, f32::NAN),
        (0.0, f32::INFINITY),
        (f32::NEG_INFINITY, 0.0),
    ] {
        assert_eq!(scroll.by(pixels(x, y)), None, "case=pixels-{x}-{y}");
        assert_eq!(scroll.by(lines(x, y)), None, "case=lines-{x}-{y}");
    }
    assert_eq!(scroll.by(pixels(0.0, 1.0)), Some((WheelUp, 1)));
}

proptest! {
    /// Conservation: below the bound, rows sent plus the fraction kept are
    /// the distance put in.
    #[test]
    fn one_direction_loses_no_distance(
        deltas in proptest::collection::vec(0.01_f32..400.0, 1..200),
        down in any::<bool>(),
        horizontal in any::<bool>(),
    ) {
        let mut scroll = Scroll::default();
        let (mut sent, mut input) = (0_u32, 0.0_f64);
        for delta in deltas {
            input += f64::from(delta);
            let delta = if down { -delta } else { delta };
            let delta = if horizontal { pixels(delta, 0.0) } else { pixels(0.0, delta) };
            if let Some((button, count)) = scroll.by(delta) {
                let want = match (horizontal, down) {
                    (false, false) => WheelUp,
                    (false, true) => WheelDown,
                    (true, false) => WheelLeft,
                    (true, true) => WheelRight,
                };
                prop_assert_eq!(button, want);
                sent += count;
            }
        }
        let (rest, size) = if horizontal { (scroll.rest.cols, 8.0) } else { (scroll.rest.rows, 20.0) };
        prop_assert!(rest.abs() < 1.0);
        let output = (f64::from(sent) + rest.abs()) * size;
        prop_assert!((output - input).abs() < 1e-2, "in={input} out={output}");
    }
}
