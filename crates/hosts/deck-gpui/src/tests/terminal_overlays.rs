//! Window-level `TerminalView` pointer, overlay, and clipboard tests.

use gpui::{
    Modifiers, MouseButton as GpuiMouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, PlatformInput, Point, ScrollDelta, ScrollEvent, TouchPhase, point, px,
};
use lattice_deck_model::{
    ChromeInput, ShellInput, ShellSurface, ViewerInput, WorkerConfig, WorkerId,
};
use lattice_input_events::{InputEvent, MouseAction, MouseButton};
use lattice_view_tree::{
    CellRange, CursorShape, Line, Run, TerminalCursor, Tone, ViewNode, ViewTree, Widget,
    encode_tree,
};

use super::{Harness, viewer};
use crate::describe::terminal::cell_metrics;
use crate::fixtures::{Fixture, apply_v1_tree, direct, iid, node};
use crate::view::overlays::CLIPBOARD_NOTICE_TIME;
use crate::view::terminal_drag::{DRAG_SCROLL_INTERVAL, DRAG_SCROLL_WHEELS};

const COLS: u32 = 8;
const ROWS: u32 = 4;
const NEW_ROWS: &str = "new-rows:placement-0:terminal";
const NOTICE: &str = "clipboard-notice:placement-0";

fn view_nodes(new_rows: u32, selection: Option<CellRange>) -> Vec<ViewNode> {
    sized_nodes(COLS, ROWS, new_rows, selection)
}

fn sized_nodes(cols: u32, rows: u32, new_rows: u32, selection: Option<CellRange>) -> Vec<ViewNode> {
    let lines = (0..rows)
        .map(|_| Line {
            runs: vec![Run {
                text: "abcdefgh".to_owned(),
                tone: Tone::Term,
                bg: None,
                attrs: 0,
            }],
        })
        .collect();
    vec![node(
        "terminal",
        None,
        Widget::TerminalView {
            cols,
            rows,
            lines,
            cursor: TerminalCursor {
                row: 0,
                col: 0,
                visible: false,
                shape: CursorShape::Block,
                blink: false,
            },
            font_size: 13,
            scrolled_rows: new_rows,
            new_rows,
            selection,
        },
    )]
}

fn selected() -> Option<CellRange> {
    Some(CellRange {
        start_row: 0,
        start_col: 0,
        end_row: 0,
        end_col: 3,
    })
}

/// A focused `TerminalView` with drained startup inputs.
pub(super) fn focused(new_rows: u32, selection: Option<CellRange>) -> Harness {
    let mut fixture = Fixture::new(&[(0, Some("running"))]);
    fixture.v1_tree(0, view_nodes(new_rows, selection));
    let mut harness = Harness::new(fixture);
    harness.cx.update(|window, _| window.activate_window());
    harness.click("header:placement-0");
    harness.cx.run_until_parked();
    let _ = harness.drain();
    harness
}

/// Shows `nodes` as the next accepted v1 tree of slot 0.
fn retree(harness: &mut Harness, nodes: Vec<ViewNode>) {
    harness
        .model
        .update(&mut harness.cx, |model, _| apply_v1_tree(model, 0, nodes));
    harness.sync();
}

/// Selects a second worker whose pane repeats every id of the first (ID-36).
fn switch_to_twin_worker(harness: &mut Harness) {
    let other = WorkerId::new("other").expect("worker id");
    harness.model.update(&mut harness.cx, |model, _| {
        let config = WorkerConfig::new(other.clone(), "other", direct());
        model.upsert_worker(config);
        let slot = [(0, Some("running"))];
        model
            .ingest_workspace(&other, &crate::fixtures::workspace(&slot))
            .expect("workspace");
        model
            .ingest_directory(&other, &crate::fixtures::directory(&slot))
            .expect("directory");
        let tree = ViewTree {
            vocabulary_version: 1,
            nodes: view_nodes(0, selected()),
        };
        model
            .apply_view_tree(&other, &iid(0), &encode_tree(&tree))
            .expect("tree");
        model
            .route_input(ShellInput::Chrome(ChromeInput::SelectWorker(other.clone())))
            .expect("worker selects");
    });
    harness.sync();
    harness.cx.run_until_parked();
}

/// Drains the inputs without the size reports of a newly measured terminal.
fn pointer_events(harness: &mut Harness) -> Vec<ShellInput> {
    let resize = |input: &ShellInput| format!("{input:?}").contains("Resize");
    let mut inputs = harness.drain();
    inputs.retain(|input| !resize(input));
    inputs
}

/// The window point at fractional cell coordinates.
fn at(harness: &mut Harness, col: f32, row: f32) -> Point<Pixels> {
    let bounds = harness
        .cx
        .debug_bounds("main:terminal")
        .expect("terminal renders");
    let metrics = cell_metrics(13);
    point(
        bounds.origin.x + px(metrics.cell_w * col),
        bounds.origin.y + px(metrics.cell_h * row),
    )
}

fn mouse(action: MouseAction, button: MouseButton, col: u32, row: u32) -> ShellInput {
    viewer(
        ShellSurface::Main,
        "terminal",
        InputEvent::Mouse {
            action,
            button,
            col,
            row,
            shift: false,
            ctrl: false,
            alt: false,
            meta: false,
        },
    )
}

fn down(harness: &mut Harness, position: Point<Pixels>, click_count: usize) {
    harness.cx.simulate_event(MouseDownEvent {
        button: GpuiMouseButton::Left,
        position,
        modifiers: Modifiers::none(),
        click_count,
        first_mouse: false,
    });
}

fn drag_to(harness: &mut Harness, position: Point<Pixels>) {
    harness.cx.simulate_event(MouseMoveEvent {
        position,
        modifiers: Modifiers::none(),
        pressed_button: Some(GpuiMouseButton::Left),
    });
}

fn up(harness: &mut Harness, position: Point<Pixels>) {
    harness.cx.simulate_event(MouseUpEvent {
        button: GpuiMouseButton::Left,
        position,
        modifiers: Modifiers::none(),
        click_count: 1,
    });
}

fn advance(harness: &mut Harness, ticks: u32) {
    for _ in 0..ticks {
        harness.cx.executor().advance_clock(DRAG_SCROLL_INTERVAL);
        harness.cx.run_until_parked();
    }
}

#[test]
fn vt_71_motion_is_sent_only_when_the_cell_changes() {
    let mut harness = focused(0, None);
    let start = at(&mut harness, 1.2, 0.5);
    down(&mut harness, start, 1);
    let _ = harness.drain();
    for col in [1.4, 1.8, 2.3, 2.6] {
        let position = at(&mut harness, col, 0.5);
        drag_to(&mut harness, position);
    }
    assert_eq!(
        harness.drain(),
        [mouse(MouseAction::Motion, MouseButton::Left, 2, 0)]
    );
}

#[test]
fn vt_72_a_drag_outside_the_grid_reports_the_edge_cell_and_releases_there() {
    let mut harness = focused(0, None);
    let start = at(&mut harness, 1.5, 1.5);
    down(&mut harness, start, 1);
    let _ = harness.drain();
    let beyond = at(&mut harness, 20.0, 1.5);
    drag_to(&mut harness, beyond);
    let outside = point(px(-50.0), at(&mut harness, 0.0, 2.5).y);
    drag_to(&mut harness, outside);
    up(&mut harness, outside);
    assert_eq!(
        harness.drain(),
        [
            mouse(MouseAction::Motion, MouseButton::Left, COLS - 1, 1),
            mouse(MouseAction::Motion, MouseButton::Left, 0, 2),
            mouse(MouseAction::Release, MouseButton::Left, 0, 2),
        ]
    );
}

#[test]
fn vt_72_a_button_pressed_outside_the_grid_is_not_clamped() {
    let mut harness = focused(0, None);
    let outside = at(&mut harness, 20.0, 1.5);
    down(&mut harness, outside, 1);
    up(&mut harness, outside);
    assert_eq!(harness.drain(), []);
}

#[test]
fn ie_65_multi_press_follows_the_press_for_counts_two_and_three() {
    let mut harness = focused(0, None);
    let position = at(&mut harness, 2.5, 1.5);
    for count in [1, 2, 3, 4] {
        down(&mut harness, position, count);
        up(&mut harness, position);
        let multi = viewer(
            ShellSurface::Main,
            "terminal",
            InputEvent::MultiPress {
                count: u32::try_from(count).expect("small"),
                col: 2,
                row: 1,
            },
        );
        let mut want = vec![mouse(MouseAction::Press, MouseButton::Left, 2, 1)];
        if count == 2 || count == 3 {
            want.push(multi);
        }
        want.push(mouse(MouseAction::Release, MouseButton::Left, 2, 1));
        assert_eq!(harness.drain(), want, "case=count-{count}");
    }
}

#[test]
fn vt_73_a_drag_above_or_below_repeats_wheel_events_until_release() {
    let cases = [
        ("above", -1.0, 0, MouseButton::WheelUp),
        ("below", 9.0, ROWS - 1, MouseButton::WheelDown),
    ];
    for (case, row, cell_row, wheel) in cases {
        let mut harness = focused(0, selected());
        let start = at(&mut harness, 1.5, 1.5);
        down(&mut harness, start, 1);
        let outside = at(&mut harness, 1.5, row);
        drag_to(&mut harness, outside);
        let _ = harness.drain();
        advance(&mut harness, 3);
        let tick = mouse(MouseAction::Wheel, wheel, 1, cell_row);
        assert_eq!(
            harness.drain(),
            vec![tick; 3 * DRAG_SCROLL_WHEELS],
            "case={case}"
        );
        up(&mut harness, outside);
        let _ = harness.drain();
        advance(&mut harness, 3);
        assert_eq!(harness.drain(), [], "case={case}-released");
    }
}

#[test]
fn vt_74_no_wheel_repeats_without_a_selection_or_back_inside() {
    let mut harness = focused(0, None);
    let start = at(&mut harness, 1.5, 1.5);
    down(&mut harness, start, 1);
    let above = at(&mut harness, 1.5, -1.0);
    drag_to(&mut harness, above);
    let _ = harness.drain();
    advance(&mut harness, 3);
    assert_eq!(harness.drain(), [], "case=no-selection");

    retree(&mut harness, view_nodes(0, selected()));
    let _ = harness.drain();
    drag_to(&mut harness, start);
    let _ = harness.drain();
    advance(&mut harness, 3);
    assert_eq!(harness.drain(), [], "case=inside-again");
}

#[test]
fn vt_78_window_deactivation_releases_the_drag_and_stops_the_repeat() {
    let mut harness = focused(0, selected());
    let start = at(&mut harness, 1.5, 1.5);
    down(&mut harness, start, 1);
    let above = at(&mut harness, 1.5, -1.0);
    drag_to(&mut harness, above);
    let _ = harness.drain();
    harness.cx.deactivate_window();
    assert_eq!(
        harness.drain(),
        [mouse(MouseAction::Release, MouseButton::Left, 1, 0)]
    );
    advance(&mut harness, 3);
    up(&mut harness, above);
    assert_eq!(harness.drain(), []);
}

#[test]
fn vt_78_losing_node_focus_releases_the_drag() {
    let mut fixture = Fixture::new(&[(0, Some("running")), (1, Some("running"))]);
    fixture.v1_tree(0, view_nodes(0, selected()));
    let mut harness = Harness::new(fixture);
    harness.cx.update(|window, _| window.activate_window());
    harness.click("header:placement-0");
    let _ = harness.drain();
    let start = at(&mut harness, 1.5, 1.5);
    down(&mut harness, start, 1);
    let above = at(&mut harness, 1.5, -1.0);
    drag_to(&mut harness, above);
    let _ = harness.drain();
    harness.model.update(&mut harness.cx, |model, _| {
        model
            .route_input(ShellInput::Chrome(ChromeInput::FocusPlacement {
                placement_id: "placement-1".to_owned(),
            }))
            .expect("placement exists");
    });
    harness.sync();
    assert_eq!(
        harness.drain(),
        [mouse(MouseAction::Release, MouseButton::Left, 1, 0)]
    );
    advance(&mut harness, 3);
    assert_eq!(harness.drain(), []);
}

#[test]
fn vt_78_a_missed_release_ends_the_drag_on_the_next_motion() {
    let mut harness = focused(0, None);
    let start = at(&mut harness, 1.5, 1.5);
    down(&mut harness, start, 1);
    let _ = harness.drain();
    let next = at(&mut harness, 3.5, 1.5);
    harness
        .cx
        .simulate_mouse_move(next, None, Modifiers::none());
    assert_eq!(
        harness.drain().first(),
        Some(&mouse(MouseAction::Release, MouseButton::Left, 1, 1))
    );
}

#[test]
fn vt_79_a_hidden_node_gets_one_release_and_the_new_node_nothing() {
    let mut harness = focused(0, selected());
    let start = at(&mut harness, 1.5, 1.5);
    down(&mut harness, start, 1);
    let above = at(&mut harness, 1.5, -1.0);
    // The renamed node sits where the first did.
    let next = at(&mut harness, 3.5, 1.5);
    drag_to(&mut harness, above);
    let _ = harness.drain();
    let mut renamed = view_nodes(0, selected());
    renamed[0].key = "other".to_owned();
    retree(&mut harness, renamed);
    let release = mouse(MouseAction::Release, MouseButton::Left, 1, 0);
    assert_eq!(pointer_events(&mut harness), [release], "case=old-node");
    advance(&mut harness, 3);
    drag_to(&mut harness, next);
    up(&mut harness, next);
    assert_eq!(pointer_events(&mut harness), [], "case=new-node");
}

#[test]
fn vt_79_a_drag_stays_with_its_worker_across_a_worker_switch() {
    let mut harness = focused(0, selected());
    let start = at(&mut harness, 1.5, 1.5);
    down(&mut harness, start, 1);
    let _ = harness.drain();
    switch_to_twin_worker(&mut harness);
    let release = ShellInput::Viewer(
        ViewerInput::new(
            iid(0),
            ShellSurface::Main,
            "terminal",
            InputEvent::Mouse {
                action: MouseAction::Release,
                button: MouseButton::Left,
                col: 1,
                row: 1,
                shift: false,
                ctrl: false,
                alt: false,
                meta: false,
            },
        )
        .on_worker(crate::fixtures::worker()),
    );
    assert_eq!(pointer_events(&mut harness), [release], "case=old-worker");
    let next = at(&mut harness, 3.5, 1.5);
    drag_to(&mut harness, next);
    up(&mut harness, next);
    assert_eq!(pointer_events(&mut harness), [], "case=new-worker");
}

#[test]
fn vt_71_leaving_the_grid_from_an_edge_cell_counts_as_motion() {
    let cases = [
        ("above", (1.5, 0.5), (1.5, -1.0), (1, 0)),
        ("below", (1.5, 2.5), (1.5, 9.0), (1, ROWS - 1)),
        ("left", (0.5, 1.5), (-1.0, 1.5), (0, 1)),
    ];
    for (case, from, to, (col, row)) in cases {
        let mut harness = focused(0, None);
        let start = at(&mut harness, from.0, from.1);
        down(&mut harness, start, 1);
        let _ = harness.drain();
        let outside = at(&mut harness, to.0, to.1);
        drag_to(&mut harness, outside);
        drag_to(&mut harness, outside);
        let motion = mouse(MouseAction::Motion, MouseButton::Left, col, row);
        assert_eq!(harness.drain(), [motion], "case={case}");
    }
}

#[test]
fn to_1_the_button_shows_only_with_new_rows() {
    let mut harness = focused(0, None);
    assert!(!harness.rendered(NEW_ROWS), "case=live");
    retree(&mut harness, view_nodes(24, None));
    assert!(harness.rendered(NEW_ROWS), "case=scrolled");
    let button = harness.cx.debug_bounds(NEW_ROWS).expect("button");
    let terminal = harness.cx.debug_bounds("main:terminal").expect("terminal");
    assert!(button.right() <= terminal.right() + px(12.0), "case=right");
    assert!(button.center().y > terminal.center().y, "case=bottom");
    assert!(
        harness.a11y_json().contains("↓ 24 new lines"),
        "case=accessible-label"
    );
}

#[test]
fn to_3_and_to_11_the_button_sends_press_and_keeps_terminal_focus() {
    let mut harness = focused(3, None);
    harness.click(NEW_ROWS);
    assert_eq!(
        harness.drain(),
        [viewer(ShellSurface::Main, "terminal", InputEvent::Press)],
        "case=press-only"
    );
    assert!(
        harness
            .focused_scope()
            .is_some_and(|scope| scope.contains("terminal")),
        "case=focus-kept"
    );
}

#[test]
fn to_11_the_button_of_the_auto_focused_pane_sends_press_directly() {
    // FU-21: the visible placement is focused from the start, so the button
    // needs no focus-first step. The focus-first path of an unfocused pane
    // is covered by `chrome_clicks_select_workers_and_focus_placements`.
    let mut fixture = Fixture::new(&[(0, Some("running"))]);
    fixture.v1_tree(0, view_nodes(3, None));
    let mut harness = Harness::new(fixture);
    let _ = harness.drain();
    harness.click(NEW_ROWS);
    let inputs = harness.drain();
    assert_eq!(
        inputs.last(),
        Some(&viewer(ShellSurface::Main, "terminal", InputEvent::Press)),
        "case=press"
    );
    assert!(
        harness
            .focused_scope()
            .is_some_and(|scope| scope.contains("terminal")),
        "case=focus-kept"
    );
}

fn write(harness: &mut Harness, text: &str) {
    let text = text.to_owned();
    harness.view.update(&mut harness.cx, |view, cx| {
        let _outcome = view.write_viewer_clipboard("placement-0", &iid(0), text, cx);
    });
    harness.cx.run_until_parked();
}

fn clipboard(harness: &mut Harness) -> Option<String> {
    harness
        .cx
        .read_from_clipboard()
        .and_then(|item| item.text())
}

#[test]
fn to_7_and_to_8_the_notice_restarts_and_then_hides() {
    let mut harness = focused(0, None);
    write(&mut harness, "one");
    assert_eq!(
        clipboard(&mut harness).as_deref(),
        Some("one"),
        "case=written"
    );
    assert!(harness.rendered(NOTICE), "case=shown");
    let most = CLIPBOARD_NOTICE_TIME - CLIPBOARD_NOTICE_TIME / 4;
    harness.cx.executor().advance_clock(most);
    write(&mut harness, "two");
    harness.cx.executor().advance_clock(most);
    harness.cx.run_until_parked();
    assert!(harness.rendered(NOTICE), "case=restarted");
    harness.cx.executor().advance_clock(CLIPBOARD_NOTICE_TIME);
    harness.cx.run_until_parked();
    assert!(!harness.rendered(NOTICE), "case=hidden");
}

#[test]
fn to_5_the_notice_sits_above_the_button_and_passes_clicks() {
    let mut harness = focused(5, None);
    write(&mut harness, "one");
    let notice = harness.cx.debug_bounds(NOTICE).expect("notice");
    let button = harness.cx.debug_bounds(NEW_ROWS).expect("button");
    assert!(notice.bottom() <= button.top(), "case=above");
    assert_eq!(notice.right(), button.right(), "case=right-aligned");
}

#[test]
fn to_10_a_press_on_the_notice_reaches_the_terminal() {
    let mut harness = focused(0, None);
    retree(&mut harness, sized_nodes(200, 60, 0, None));
    let _ = harness.drain();
    write(&mut harness, "one");
    let notice = harness.cx.debug_bounds(NOTICE).expect("notice");
    down(&mut harness, notice.center(), 1);
    let inputs = format!("{:?}", harness.drain());
    assert!(inputs.contains("Mouse"), "case=press-passes {inputs}");
}

#[test]
fn to_15_the_notice_goes_away_with_its_pane() {
    let mut harness = focused(0, None);
    write(&mut harness, "one");
    let empty = Fixture::new(&[]).frame();
    let before = harness
        .model
        .read_with(&harness.cx, |model, _| model.shell_frame());
    harness
        .view
        .update(&mut harness.cx, |view, cx| view.set_frame(empty, cx));
    harness.cx.run_until_parked();
    harness
        .view
        .update(&mut harness.cx, |view, cx| view.set_frame(before, cx));
    harness.cx.run_until_parked();
    assert!(!harness.rendered(NOTICE));
}

#[test]
fn ef_31_an_inactive_window_drops_the_write_and_shows_nothing() {
    let mut harness = focused(0, None);
    write(&mut harness, "kept");
    harness.cx.executor().advance_clock(CLIPBOARD_NOTICE_TIME);
    harness.cx.deactivate_window();
    write(&mut harness, "from a background program");
    assert_eq!(clipboard(&mut harness).as_deref(), Some("kept"));
    assert!(!harness.rendered(NOTICE));
}

// TO-15, ID-36: another worker's pane with the same placement and instance ids
// does not inherit the notice.
#[test]
fn to_15_the_notice_stays_with_its_worker() {
    let mut harness = focused(0, None);
    write(&mut harness, "one");
    switch_to_twin_worker(&mut harness);
    assert!(
        !harness.rendered("clipboard-notice:placement-0"),
        "case=other-worker"
    );
}

/// Scrolls at `position` and returns whether the event went on past the
/// terminal.
fn scroll(harness: &mut Harness, position: Point<Pixels>, delta: ScrollDelta) -> bool {
    let event = PlatformInput::Scroll(ScrollEvent {
        position,
        delta,
        touch_phase: TouchPhase::Moved,
        ..ScrollEvent::default()
    });
    let result = harness
        .cx
        .update(|window, cx| window.dispatch_event(event, cx));
    harness.cx.run_until_parked();
    result.propagate
}

/// Wheel events the focused terminal gets for one row of pixels.
pub(super) fn wheels_of_one_row(harness: &mut Harness) -> usize {
    harness.click("header:placement-0");
    let position = at(harness, 2.5, 1.5);
    let _ = pointer_events(harness);
    scroll(harness, position, row_pixels(1.0));
    let wheel = mouse(MouseAction::Wheel, MouseButton::WheelUp, 2, 1);
    let events = pointer_events(harness);
    events.iter().filter(|event| **event == wheel).count()
}

/// A vertical pixel delta of `rows` rows.
fn row_pixels(rows: f32) -> ScrollDelta {
    ScrollDelta::Pixels(point(px(0.0), px(cell_metrics(13).cell_h * rows)))
}

#[test]
fn vt_85_vt_91_a_part_of_a_row_is_consumed_and_a_whole_row_sends_one_wheel() {
    let mut harness = focused(0, None);
    let position = at(&mut harness, 2.5, 1.5);
    for step in 0..3 {
        let passed = scroll(&mut harness, position, row_pixels(0.25));
        assert!(!passed, "case=consumed-{step}");
        assert_eq!(harness.drain(), [], "case=part-{step}");
    }
    assert!(!scroll(&mut harness, position, row_pixels(0.25)));
    let up = mouse(MouseAction::Wheel, MouseButton::WheelUp, 2, 1);
    assert_eq!(harness.drain(), [up], "case=whole");
}

#[test]
fn vt_92_one_scroll_event_sends_at_most_the_visible_rows() {
    let mut harness = focused(0, None);
    let position = at(&mut harness, 2.5, 1.5);
    scroll(&mut harness, position, row_pixels(-50.0));
    let down = mouse(MouseAction::Wheel, MouseButton::WheelDown, 2, 1);
    assert_eq!(harness.drain(), vec![down; ROWS as usize], "case=bound");
    harness.cx.simulate_input("x");
    assert_eq!(harness.drain().len(), 1, "case=key-after");
}

#[test]
fn vt_83_the_visible_terminal_takes_the_scroll_without_a_click() {
    // FU-21: the visible placement is focused from the start, so the wheel
    // is consumed without any prior click. The unfocused pass-through of
    // VT-83 needs two side-by-side panes, which the flat v1 layout of the
    // fixture does not produce.
    let mut fixture = Fixture::new(&[(0, Some("running"))]);
    fixture.v1_tree(0, view_nodes(0, None));
    let mut harness = Harness::new(fixture);
    let _ = harness.drain();
    let position = at(&mut harness, 2.5, 1.5);
    assert!(!scroll(&mut harness, position, row_pixels(2.0)));
    assert_eq!(harness.drain().len(), 2, "case=wheel-rows");
}

/// The wheels of 0.75 row, `between`, then 0.5 row at the same terminal.
fn wheels_after(case: &str, between: impl FnOnce(&mut Harness)) -> Vec<ShellInput> {
    let mut fixture = Fixture::new(&[(0, Some("running")), (1, Some("running"))]);
    fixture.v1_tree(0, view_nodes(0, None));
    let mut harness = Harness::new(fixture);
    harness.click("header:placement-0");
    let position = at(&mut harness, 2.5, 1.5);
    assert!(
        !scroll(&mut harness, position, row_pixels(0.75)),
        "case={case}"
    );
    between(&mut harness);
    let _ = harness.drain();
    let position = at(&mut harness, 2.5, 1.5);
    assert!(
        !scroll(&mut harness, position, row_pixels(0.5)),
        "case={case}"
    );
    harness.drain()
}

#[test]
fn vt_89_losing_focus_or_the_node_clears_the_fraction() {
    let hide_and_show = |harness: &mut Harness| {
        let mut renamed = view_nodes(0, None);
        renamed[0].key = "other".to_owned();
        retree(harness, renamed);
        retree(harness, view_nodes(0, None));
    };
    let refocus = |harness: &mut Harness| {
        harness.click("header:placement-1");
        harness.click("header:placement-0");
    };
    assert_eq!(wheels_after("kept", |_| {}).len(), 1, "case=kept");
    assert_eq!(wheels_after("focus", refocus), [], "case=focus");
    assert_eq!(wheels_after("hidden", hide_and_show), [], "case=hidden");
}

// VT-89, ID-36: both panes are focused and share every id.
#[test]
fn vt_89_another_worker_clears_the_fraction() {
    let mut harness = focused(0, None);
    switch_to_twin_worker(&mut harness);
    harness.click("header:placement-0");
    let position = at(&mut harness, 2.5, 1.5);
    assert!(!scroll(&mut harness, position, row_pixels(0.75)));
    harness.model.update(&mut harness.cx, |model, _| {
        let first = ChromeInput::SelectWorker(crate::fixtures::worker());
        model
            .route_input(ShellInput::Chrome(first))
            .expect("worker selects");
    });
    harness.sync();
    let _ = harness.drain();
    let position = at(&mut harness, 2.5, 1.5);
    assert!(!scroll(&mut harness, position, row_pixels(0.5)));
    assert_eq!(harness.drain(), []);
}

/// IE-57: a font size change alone reports the new cells once.
#[test]
fn a_changed_font_size_measures_the_grid_again() {
    let mut harness = focused(0, None);
    let sized = |size: u32| {
        let mut nodes = view_nodes(0, None);
        if let Widget::TerminalView { font_size, .. } = &mut nodes[0].widget {
            *font_size = size;
        }
        nodes
    };
    let resizes = |harness: &mut Harness| {
        harness.cx.run_until_parked();
        let mut inputs = harness.drain();
        inputs.retain(|input| format!("{input:?}").contains("Resize"));
        inputs
    };
    retree(&mut harness, sized(26));
    let large = resizes(&mut harness);
    assert_eq!(large.len(), 1, "case=larger");
    retree(&mut harness, sized(13));
    let normal = resizes(&mut harness);
    assert_eq!(normal.len(), 1, "case=back");
    assert_ne!(large, normal);
    retree(&mut harness, sized(13));
    assert_eq!(resizes(&mut harness), [], "case=equal");
}
