use std::time::Duration;

use super::*;

#[test]
fn aw_10_the_countdown_rounds_up_to_whole_seconds() {
    let cases = [
        (Duration::from_secs(52), "connecting · 52 s left"),
        (Duration::from_millis(51_001), "connecting · 52 s left"),
        (Duration::from_millis(1), "connecting · 1 s left"),
        (Duration::ZERO, "connecting · 0 s left"),
    ];
    for (left, want) in cases {
        assert_eq!(connecting_copy(Some(left)), want, "case={left:?}");
    }
    assert_eq!(connecting_copy(None), "connecting");
}

#[test]
fn aw_16_and_aw_17_failure_copy() {
    assert_eq!(failed_copy("pair.json"), "failed · pair.json");
    assert_eq!(failed_advice("pair.json"), None);
    assert_eq!(
        failed_advice("pair.timeout"),
        Some("Check that lattice pair still waits on the worker.")
    );
}

#[test]
fn paste_field_border_lets_error_win_over_focus_and_hover() {
    let cases = [
        (false, false, color::LINE_STRONG),
        (false, true, color::ACCENT),
        (true, false, state::ERROR),
        (true, true, state::ERROR),
    ];
    for (has_error, focused, want) in cases {
        assert_eq!(
            paste_field_border(has_error, focused),
            want,
            "case=error:{has_error},focused:{focused}"
        );
    }
    assert_eq!(paste_field_hover_border(), color::FG_DIM);
}
