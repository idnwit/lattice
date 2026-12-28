use std::collections::BTreeSet;

use gpui::{ScrollDelta, point, px};
use lattice_deck_model::ShellSurface;
use lattice_workspace::InstanceId;

use super::*;

fn target() -> TerminalInputTarget {
    TerminalInputTarget {
        scope: "main/iid/11:placement-0/6:7:terminal".to_owned(),
        instance: InstanceId::new("0123456789abcdef0123456789abcdef").expect("fixture id"),
        surface: ShellSurface::Main,
        key: "terminal".to_owned(),
        placement: Some("placement-0".to_owned()),
    }
}

fn committed(cols: u32, rows: u32) -> CellCount {
    CellCount { cols, rows }
}

fn measurement(width: f32, height: f32) -> TerminalMeasurement {
    let metrics = crate::describe::terminal::cell_metrics(13);
    TerminalMeasurement {
        origin_x: 10.0,
        origin_y: 20.0,
        width,
        height,
        font_size: 13,
        cell_w: metrics.cell_w,
        cell_h: metrics.cell_h,
        cols: 80,
        rows: 24,
    }
}

#[test]
fn focus_gain_emits_measured_cells_and_loss_clears_pending() {
    let target = target();
    let mut states = TerminalStates::default();
    states.sync(&target, false, committed(80, 24));
    states.record_measurement(&target, measurement(780.0, 480.0));
    assert_eq!(states.take_pending_resize(&target.scope), None);
    states.sync(&target, true, committed(80, 24));
    assert_eq!(
        states.take_pending_resize(&target.scope),
        Some(CellCount {
            cols: 100,
            rows: 24
        })
    );
    assert_eq!(states.take_pending_resize(&target.scope), None);
    states.record_measurement(&target, measurement(390.0, 480.0));
    states.sync(&target, false, committed(80, 24));
    assert_eq!(states.take_pending_resize(&target.scope), None);
    states.sync(&target, true, committed(80, 24));
    states.record_measurement(&target, measurement(390.0, 480.0));
    assert_eq!(
        states.take_pending_resize(&target.scope),
        Some(CellCount { cols: 50, rows: 24 })
    );
}

#[test]
fn measurements_coalesce_and_unchanged_cells_are_suppressed() {
    let target = target();
    let mut states = TerminalStates::default();
    states.sync(&target, true, committed(80, 24));
    states.record_measurement(&target, measurement(780.0, 480.0));
    states.record_measurement(&target, measurement(390.0, 480.0));
    assert_eq!(
        states.take_pending_resize(&target.scope),
        Some(CellCount { cols: 50, rows: 24 })
    );
    states.record_measurement(&target, measurement(390.0, 480.0));
    assert_eq!(states.take_pending_resize(&target.scope), None);
}

#[test]
fn pointer_cells_and_placement_scope_come_from_measured_geometry() {
    let target = target();
    let mut states = TerminalStates::default();
    states.sync(&target, true, committed(80, 24));
    states.record_measurement(&target, measurement(780.0, 480.0));
    let mut seen = BTreeSet::from([target.scope.clone()]);
    assert_eq!(
        states.scope_for_placement("placement-0", &seen),
        Some(target.scope.as_str())
    );
    assert!(states.contains(&target.scope));
    let geometry = states.geometry(&target.scope).expect("geometry recorded");
    assert_eq!(
        geometry.cell_at(10.0 + 7.8 * 1.5, 20.0 + 20.0 * 2.5),
        Some((1, 2))
    );
    seen.clear();
    states.retain_seen(&seen);
    assert!(!states.contains(&target.scope));
    seen.insert(target.scope.clone());
    states.sync(&target, true, committed(80, 24));
    states.retain_seen(&seen);
    assert!(states.contains(&target.scope));
}

#[test]
fn new_committed_size_requeues_measured_resize_unless_it_matches_last_sent() {
    let target = target();
    let mut states = TerminalStates::default();
    states.sync(&target, true, committed(100, 24));
    states.record_measurement(&target, measurement(780.0, 480.0));
    assert_eq!(
        states.take_pending_resize(&target.scope),
        Some(committed(100, 24))
    );
    states.sync(&target, true, committed(80, 24));
    assert_eq!(
        states.take_pending_resize(&target.scope),
        Some(committed(100, 24)),
        "a fresh 80-column commit re-emits the measured 100 columns"
    );
    states.sync(&target, true, committed(100, 24));
    states.record_measurement(&target, measurement(780.0, 480.0));
    assert_eq!(
        states.take_pending_resize(&target.scope),
        None,
        "a commit matching the last emitted size stays suppressed"
    );
}

#[test]
fn measurements_for_unrendered_scopes_do_not_resurrect_runtime() {
    let target = target();
    let mut states = TerminalStates::default();
    states.record_measurement(&target, measurement(780.0, 480.0));
    assert!(!states.contains(&target.scope));
    assert_eq!(
        states.scope_for_placement("placement-0", &BTreeSet::new()),
        None
    );
    assert_eq!(states.take_pending_resize(&target.scope), None);
}

#[test]
fn vt_83_each_terminal_adds_up_its_own_distance() {
    let first = target();
    let second = TerminalInputTarget {
        scope: "main/iid/11:placement-0/6:5:other".to_owned(),
        key: "other".to_owned(),
        ..target()
    };
    let mut states = TerminalStates::default();
    for target in [&first, &second] {
        states.sync(target, true, committed(80, 24));
        states.record_measurement(target, measurement(780.0, 480.0));
    }
    let cell_h = crate::describe::terminal::cell_metrics(13).cell_h;
    let event = ScrollEvent {
        delta: ScrollDelta::Pixels(point(px(0.0), px(cell_h * 0.75))),
        ..ScrollEvent::default()
    };
    let mut scroll = |target: &TerminalInputTarget| states.scrolled(&target.scope, &event, false);
    let up = Some((MouseButton::WheelUp, 1));
    assert_eq!(scroll(&first), None, "case=first");
    assert_eq!(scroll(&second), None, "case=second");
    assert_eq!(scroll(&first), up, "case=first-again");
    assert_eq!(scroll(&second), up, "case=second-again");
}

#[test]
fn vt_98_one_speed_scrolls_every_terminal() {
    let first = target();
    let second = TerminalInputTarget {
        scope: "main/iid/11:placement-0/6:5:other".to_owned(),
        key: "other".to_owned(),
        ..target()
    };
    let mut states = TerminalStates::default();
    for target in [&first, &second] {
        states.sync(target, true, committed(80, 24));
        states.record_measurement(target, measurement(780.0, 480.0));
    }
    states.set_scroll_speed(ScrollSpeed::try_new(200).expect("speed"));
    let cell_h = crate::describe::terminal::cell_metrics(13).cell_h;
    let event = ScrollEvent {
        delta: ScrollDelta::Pixels(point(px(0.0), px(cell_h))),
        ..ScrollEvent::default()
    };
    for target in [&first, &second] {
        let got = states.scrolled(&target.scope, &event, false);
        assert_eq!(got, Some((MouseButton::WheelUp, 2)));
    }
}
