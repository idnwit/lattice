//! Window-level terminal rendering, focus, resize, and input routing tests.

use std::sync::mpsc::sync_channel;

use gpui::{
    Bounds, KeyDownEvent, Keystroke, Modifiers, MouseButton as GpuiMouseButton, OperatingSystem,
    Pixels, PlatformInfo, PlatformTarget, ScrollDelta, ScrollEvent, point,
};
use lattice_deck_model::{ChromeInput, DestructiveTarget, ShellInput, ShellSurface};
use lattice_input_events::{InputEvent, KeyName, MouseAction, MouseButton};

use super::{Harness, viewer};
use crate::describe::terminal::{cell_metrics, measure_terminal_cells};
use crate::fixtures::{Fixture, apply_v1_tree, terminal_nodes};

fn terminal_fixture() -> Fixture {
    let mut fixture = Fixture::new(&[(0, Some("running"))]);
    fixture.v1_tree(0, terminal_nodes());
    fixture
}

fn focused_terminal() -> Harness {
    let mut harness = Harness::new(terminal_fixture());
    let _ = harness.drain();
    harness.click("header:placement-0");
    harness.cx.run_until_parked();
    harness
}

fn terminal_bounds(harness: &mut Harness) -> Bounds<Pixels> {
    harness
        .cx
        .debug_bounds("main:terminal")
        .expect("terminal renders with bounds")
}

fn expected_resize(bounds: Bounds<Pixels>) -> ShellInput {
    let (cols, rows) =
        measure_terminal_cells(bounds.size.width.as_f32(), bounds.size.height.as_f32(), 13);
    viewer(
        ShellSurface::Main,
        "terminal",
        InputEvent::Resize { cols, rows },
    )
}

fn key(name: KeyName, shift: bool, ctrl: bool, alt: bool, meta: bool) -> InputEvent {
    InputEvent::Key {
        name,
        shift,
        ctrl,
        alt,
        meta,
    }
}

#[test]
fn terminal_widget_renders_focuses_and_emits_resize_before_later_input() {
    let mut harness = Harness::new(terminal_fixture());
    let bounds = terminal_bounds(&mut harness);
    assert!(
        harness
            .focused_scope()
            .is_none_or(|scope| !scope.contains("terminal"))
    );
    harness.click("header:placement-0");
    harness.cx.run_until_parked();
    assert_eq!(
        harness.drain(),
        [
            ShellInput::Chrome(ChromeInput::FocusPlacement {
                placement_id: "placement-0".to_owned()
            }),
            expected_resize(bounds),
        ],
        "focus change emits resize for the measured cells before later input"
    );
    assert!(
        harness
            .focused_scope()
            .is_some_and(|scope| scope.contains("terminal")),
        "focused placement moves keyboard focus to its terminal"
    );
    harness.cx.simulate_input("a");
    assert_eq!(
        harness.drain(),
        [viewer(
            ShellSurface::Main,
            "terminal",
            key(
                KeyName::Character("a".to_owned()),
                false,
                false,
                false,
                false
            )
        )]
    );
}

#[test]
fn terminal_click_focuses_placement_and_resizes_before_mouse_press() {
    let mut harness = Harness::new(terminal_fixture());
    let _ = harness.drain();
    let position = cell_position(&mut harness);
    harness
        .cx
        .simulate_mouse_down(position, GpuiMouseButton::Left, Modifiers::none());
    let bounds = terminal_bounds(&mut harness);
    let want = [
        ShellInput::Chrome(ChromeInput::FocusPlacement {
            placement_id: "placement-0".to_owned(),
        }),
        expected_resize(bounds),
        viewer(
            ShellSurface::Main,
            "terminal",
            mouse_event(MouseAction::Press, MouseButton::Left, Modifiers::none()),
        ),
    ];
    assert_eq!(harness.drain(), want);
    harness
        .cx
        .simulate_mouse_up(position, GpuiMouseButton::Left, Modifiers::none());
    assert_eq!(
        harness.drain(),
        [viewer(
            ShellSurface::Main,
            "terminal",
            mouse_event(MouseAction::Release, MouseButton::Left, Modifiers::none()),
        )]
    );
}

#[test]
fn terminal_keys_map_names_unicode_modifiers_and_repeat() {
    let mut harness = focused_terminal();
    let _ = harness.drain();
    harness.cx.simulate_input("é");
    harness.cx.simulate_keystrokes("ctrl-c escape tab f1 up");
    let keystroke = Keystroke {
        modifiers: Modifiers::none(),
        key: "a".to_owned(),
        key_char: Some("a".to_owned()),
    };
    harness.cx.simulate_event(KeyDownEvent {
        keystroke,
        is_held: true,
        prefer_character_input: false,
    });
    let expected = [
        key(
            KeyName::Character("é".to_owned()),
            false,
            false,
            false,
            false,
        ),
        key(
            KeyName::Character("c".to_owned()),
            false,
            true,
            false,
            false,
        ),
        key(KeyName::Escape, false, false, false, false),
        key(KeyName::Tab, false, false, false, false),
        key(KeyName::F1, false, false, false, false),
        key(KeyName::ArrowUp, false, false, false, false),
        key(
            KeyName::Character("a".to_owned()),
            false,
            false,
            false,
            false,
        ),
    ];
    let got = harness.drain();
    let want: Vec<_> = expected
        .into_iter()
        .map(|event| viewer(ShellSurface::Main, "terminal", event))
        .collect();
    assert_eq!(got, want);
}

#[test]
fn terminal_chrome_chords_never_reach_the_viewer() {
    let mut harness = focused_terminal();
    let _ = harness.drain();
    set_platform(&mut harness, false);
    harness.cx.simulate_keystrokes(
        "cmd-k cmd-d cmd-shift-d cmd-w cmd-shift-enter ctrl-shift-d ctrl-shift-w ctrl-alt-shift-d ctrl-alt-shift-t ctrl-alt-shift-enter alt-left alt-right",
    );
    assert!(
        harness.drain().is_empty(),
        "chrome chords stay with the deck"
    );
    // Force kill opens its confirmation instead of reaching the viewer.
    harness.cx.simulate_keystrokes("cmd-shift-w");
    assert!(matches!(
        harness.drain().as_slice(),
        [ShellInput::Chrome(ChromeInput::OpenDestructiveConfirm(_))]
    ));
}

#[test]
fn terminal_unbound_chords_pass_and_bound_ones_run() {
    let mut harness = focused_terminal();
    let _ = harness.drain();
    set_platform(&mut harness, false);
    harness.cx.simulate_keystrokes("ctrl-shift-enter");
    assert_eq!(
        harness.drain(),
        [viewer(
            ShellSurface::Main,
            "terminal",
            key(KeyName::Enter, true, true, false, false)
        )],
        "Ctrl+Shift+Enter is not an IN-1 chord and passes to terminal"
    );

    harness.cx.simulate_keystrokes("ctrl-alt-shift-w");
    harness.cx.run_until_parked();
    assert!(
        harness.rendered(crate::render::destructive_confirm::OVERLAY_SELECTOR),
        "Ctrl+Alt+Shift+W from focused terminal opens confirmation overlay"
    );
    assert!(matches!(
        harness.drain().as_slice(),
        [ShellInput::Chrome(ChromeInput::OpenDestructiveConfirm(
            DestructiveTarget::TabKill { .. }
        ))]
    ));
}

#[test]
fn terminal_non_chord_super_and_ctrl_shift_keep_their_modifiers() {
    let mut harness = focused_terminal();
    let _ = harness.drain();
    harness.cx.simulate_keystrokes("cmd-a ctrl-shift-left");
    let want = [
        key(
            KeyName::Character("a".to_owned()),
            false,
            false,
            false,
            true,
        ),
        key(KeyName::ArrowLeft, true, true, false, false),
    ]
    .map(|event| viewer(ShellSurface::Main, "terminal", event));
    assert_eq!(harness.drain(), want);
}

fn set_platform(harness: &mut Harness, macos: bool) {
    let os = if macos {
        OperatingSystem::Mac
    } else {
        OperatingSystem::Linux
    };
    harness.cx.set_platform_info(PlatformInfo {
        os,
        target: PlatformTarget::Native,
    });
}

#[test]
fn terminal_paste_chord_uses_cmd_v_on_macos() {
    let mut harness = focused_terminal();
    let _ = harness.drain();
    set_platform(&mut harness, true);
    harness
        .cx
        .write_to_clipboard(gpui::ClipboardItem::new_string("hello\n".to_owned()));
    harness.cx.simulate_keystrokes("cmd-v");
    assert_eq!(
        harness.drain(),
        [viewer(
            ShellSurface::Main,
            "terminal",
            InputEvent::Paste {
                text: "hello\n".to_owned()
            }
        )]
    );
}

#[test]
fn terminal_paste_chord_uses_ctrl_shift_v_elsewhere_and_bare_ctrl_passes() {
    let mut harness = focused_terminal();
    let _ = harness.drain();
    set_platform(&mut harness, false);
    harness
        .cx
        .write_to_clipboard(gpui::ClipboardItem::new_string("hello\n".to_owned()));
    harness.cx.simulate_keystrokes("ctrl-shift-v");
    assert_eq!(
        harness.drain(),
        [viewer(
            ShellSurface::Main,
            "terminal",
            InputEvent::Paste {
                text: "hello\n".to_owned()
            }
        )]
    );
    harness.cx.simulate_keystrokes("ctrl-v");
    assert_eq!(
        harness.drain(),
        [viewer(
            ShellSurface::Main,
            "terminal",
            key(
                KeyName::Character("v".to_owned()),
                false,
                true,
                false,
                false
            )
        )],
        "bare Ctrl+V reaches the terminal per IN-20"
    );
}

fn cell_position(harness: &mut Harness) -> gpui::Point<Pixels> {
    let bounds = terminal_bounds(harness);
    let metrics = cell_metrics(13);
    point(
        bounds.origin.x + gpui::px(metrics.cell_w * 1.5),
        bounds.origin.y + gpui::px(metrics.cell_h * 0.5),
    )
}

fn mouse_event(action: MouseAction, button: MouseButton, modifiers: Modifiers) -> InputEvent {
    InputEvent::Mouse {
        action,
        button,
        col: 1,
        row: 0,
        shift: modifiers.shift,
        ctrl: modifiers.control,
        alt: modifiers.alt,
        meta: modifiers.platform,
    }
}

#[test]
fn terminal_mouse_events_map_cells_buttons_actions_and_modifiers() {
    let mut harness = focused_terminal();
    let _ = harness.drain();
    let position = cell_position(&mut harness);
    harness
        .cx
        .simulate_mouse_down(position, GpuiMouseButton::Left, Modifiers::shift());
    let next = position + point(gpui::px(cell_metrics(13).cell_w), gpui::px(0.0));
    harness
        .cx
        .simulate_mouse_move(next, Some(GpuiMouseButton::Left), Modifiers::alt());
    harness
        .cx
        .simulate_mouse_up(position, GpuiMouseButton::Left, Modifiers::none());
    let mut moved = mouse_event(MouseAction::Motion, MouseButton::Left, Modifiers::alt());
    if let InputEvent::Mouse { col, .. } = &mut moved {
        *col = 2;
    }
    let want = [
        mouse_event(MouseAction::Press, MouseButton::Left, Modifiers::shift()),
        moved,
        mouse_event(MouseAction::Release, MouseButton::Left, Modifiers::none()),
    ]
    .map(|event| viewer(ShellSurface::Main, "terminal", event));
    assert_eq!(harness.drain(), want);
}

#[test]
fn terminal_scroll_maps_wheel_actions_with_modifiers() {
    let mut harness = focused_terminal();
    let _ = harness.drain();
    let position = cell_position(&mut harness);
    let want = viewer(
        ShellSurface::Main,
        "terminal",
        mouse_event(
            MouseAction::Wheel,
            MouseButton::WheelDown,
            Modifiers::control(),
        ),
    );
    // A macOS line is three rows, and VT-92 bounds them to the two shown.
    for (macos, rows) in [(false, 1), (true, 2)] {
        set_platform(&mut harness, macos);
        harness.cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Lines(point(0.0, -1.0)),
            modifiers: Modifiers::control(),
            ..Default::default()
        });
        assert_eq!(harness.drain(), vec![want.clone(); rows], "macos={macos}");
    }
}

#[test]
fn terminal_frame_stays_unchanged_by_input_and_window_resize_routes_resize() {
    let mut harness = focused_terminal();
    let _ = harness.drain();
    let before = harness
        .model
        .read_with(&harness.cx, |model, _| model.shell_frame());
    harness.cx.simulate_input("x");
    assert_eq!(
        harness.drain(),
        [viewer(
            ShellSurface::Main,
            "terminal",
            key(
                KeyName::Character("x".to_owned()),
                false,
                false,
                false,
                false
            )
        )]
    );
    let after = harness
        .model
        .read_with(&harness.cx, |model, _| model.shell_frame());
    assert_eq!(before, after, "host input never predicts terminal output");
    harness
        .cx
        .simulate_resize(gpui::size(gpui::px(640.0), gpui::px(420.0)));
    harness.cx.run_until_parked();
    let bounds = terminal_bounds(&mut harness);
    assert_eq!(harness.drain(), [expected_resize(bounds)]);
}

fn renamed_terminal(key: &str) -> Vec<lattice_view_tree::ViewNode> {
    let mut nodes = terminal_nodes();
    if let Some(node) = nodes.first_mut() {
        node.key = key.to_owned();
    }
    nodes
}

#[test]
fn terminal_arriving_in_focused_loading_pane_takes_keyboard_focus() {
    let mut harness = Harness::new(Fixture::new(&[(0, Some("running"))]));
    harness.click("header:placement-0");
    harness.cx.run_until_parked();
    let _ = harness.drain();
    assert!(
        !harness
            .focused_scope()
            .is_some_and(|scope| scope.contains("terminal"))
    );
    harness.model.update(&mut harness.cx, |model, _| {
        apply_v1_tree(model, 0, terminal_nodes());
    });
    harness.sync();
    assert!(
        harness
            .focused_scope()
            .is_some_and(|scope| scope.contains("terminal")),
        "a terminal arriving in the focused placement takes focus: {:?}",
        harness.focused_scope()
    );
    let _ = harness.drain();
    harness.cx.simulate_input("a");
    assert_eq!(
        harness.drain(),
        [viewer(
            ShellSurface::Main,
            "terminal",
            key(
                KeyName::Character("a".to_owned()),
                false,
                false,
                false,
                false
            )
        )]
    );
}

#[test]
fn recreated_terminal_scope_in_focused_placement_takes_keyboard_focus() {
    let mut fixture = Fixture::new(&[(0, Some("running"))]);
    fixture.v1_tree(0, renamed_terminal("terminal-a"));
    let mut harness = Harness::new(fixture);
    let _ = harness.drain();
    harness.click("header:placement-0");
    harness.cx.run_until_parked();
    let _ = harness.drain();
    harness.model.update(&mut harness.cx, |model, _| {
        apply_v1_tree(model, 0, renamed_terminal("terminal-b"));
    });
    harness.sync();
    let _ = harness.drain();
    assert!(
        harness
            .focused_scope()
            .is_some_and(|scope| scope.contains("terminal-b")),
        "recreated terminal scope takes focus: {:?}",
        harness.focused_scope()
    );
    harness.cx.simulate_input("b");
    assert_eq!(
        harness.drain(),
        [viewer(
            ShellSurface::Main,
            "terminal-b",
            key(
                KeyName::Character("b".to_owned()),
                false,
                false,
                false,
                false
            )
        )]
    );
}

/// Another deck resized the terminal: the latest resize wins.
#[test]
fn a_size_set_elsewhere_is_not_answered() {
    let mut harness = focused_terminal();
    let _ = harness.drain();
    let mut nodes = terminal_nodes();
    if let Some(node) = nodes.first_mut()
        && let lattice_view_tree::Widget::Terminal { cols, .. } = &mut node.widget
    {
        *cols = 40;
    }
    harness.model.update(&mut harness.cx, |model, _| {
        apply_v1_tree(model, 0, nodes);
    });
    harness.sync();
    assert_eq!(harness.drain(), [], "case=other deck");
    harness
        .cx
        .simulate_resize(gpui::size(gpui::px(640.0), gpui::px(420.0)));
    harness.cx.run_until_parked();
    let resized = terminal_bounds(&mut harness);
    assert_eq!(harness.drain(), [expected_resize(resized)], "case=own");
}

fn terminal_with_tools_nodes() -> Vec<lattice_view_tree::ViewNode> {
    use crate::fixtures::node;
    use lattice_view_tree::Widget;

    let mut nodes = vec![node("root", None, Widget::Column { gap: 2, grow: true })];
    let mut term = terminal_nodes();
    if let Some(first) = term.first_mut() {
        first.parent = Some("root".to_owned());
    }
    nodes.extend(term);
    nodes.push(node(
        "@ext/tools",
        Some("root"),
        Widget::Column {
            gap: 1,
            grow: false,
        },
    ));
    nodes.push(node(
        "tool-press",
        Some("@ext/tools"),
        Widget::Button {
            label: "Tool".to_owned(),
            enabled: true,
        },
    ));
    nodes
}

fn assert_tools_button_keeps_focus(harness: &mut Harness) {
    harness.click("tools:tool-press");
    assert!(
        harness
            .focused_scope()
            .is_some_and(|scope| scope.contains("tool-press")),
        "clicking tools button moves GPUI focus to tools: {:?}",
        harness.focused_scope()
    );
    let _ = harness.drain();
    // Unrelated re-renders must not steal keyboard focus away from Tools.
    harness.sync();
    assert!(
        harness
            .focused_scope()
            .is_some_and(|scope| scope.contains("tool-press")),
        "re-render keeps GPUI focus in tools: {:?}",
        harness.focused_scope()
    );
}

fn assert_terminal_focused(harness: &mut Harness) {
    assert!(
        harness
            .focused_scope()
            .is_some_and(|scope| scope.contains("terminal")),
        "terminal did not hold GPUI focus: {:?}",
        harness.focused_scope()
    );
}

#[test]
fn terminal_focus_restores_on_pane_terminal_and_header_clicks_without_stealing_tools_focus() {
    let mut fixture = Fixture::new(&[(0, Some("running"))]);
    fixture.v1_tree(0, terminal_with_tools_nodes());
    let mut harness = Harness::new(fixture);
    let _ = harness.drain();

    harness.click("header:placement-0");
    harness.cx.run_until_parked();
    let _ = harness.drain();
    assert_terminal_focused(&mut harness);

    // 1. Clicking pane-body padding restores terminal focus without re-emitting FocusPlacement.
    assert_tools_button_keeps_focus(&mut harness);
    let pane_bounds = harness
        .cx
        .debug_bounds("pane-body:placement-0")
        .expect("pane-body renders");
    harness.cx.simulate_click(
        pane_bounds.origin + point(gpui::px(2.0), gpui::px(2.0)),
        Modifiers::none(),
    );
    harness.cx.run_until_parked();
    assert_terminal_focused(&mut harness);
    assert!(harness.drain().is_empty());

    // 2. Clicking inside the terminal body restores terminal focus immediately on mouse down.
    assert_tools_button_keeps_focus(&mut harness);
    let position = cell_position(&mut harness);
    harness
        .cx
        .simulate_mouse_down(position, GpuiMouseButton::Left, Modifiers::none());
    assert_terminal_focused(&mut harness);
    harness
        .cx
        .simulate_mouse_up(position, GpuiMouseButton::Left, Modifiers::none());
    let _ = harness.drain();

    // 3. Clicking the pane header restores terminal focus even when placement is already focused.
    assert_tools_button_keeps_focus(&mut harness);
    harness.click("header:placement-0");
    assert_terminal_focused(&mut harness);
    assert!(harness.drain().is_empty());

    harness.cx.simulate_input("a");
    let expected = key(
        KeyName::Character("a".to_owned()),
        false,
        false,
        false,
        false,
    );
    assert_eq!(
        harness.drain(),
        [viewer(ShellSurface::Main, "terminal", expected)]
    );
}

#[test]
fn terminal_focus_restores_on_tab_bar_and_active_tab_clicks() {
    let mut fixture = Fixture::new(&[(0, Some("running"))]);
    fixture.v1_tree(0, terminal_with_tools_nodes());
    let mut harness = Harness::new(fixture);
    let _ = harness.drain();

    harness.click("header:placement-0");
    harness.cx.run_until_parked();
    let _ = harness.drain();
    assert_terminal_focused(&mut harness);

    // 1. Clicking empty space on the tab bar restores terminal focus without FocusPlacement.
    assert_tools_button_keeps_focus(&mut harness);
    let bar_bounds = harness
        .cx
        .debug_bounds("chrome:tab-bar")
        .expect("tab bar renders");
    harness.cx.simulate_click(
        gpui::point(
            bar_bounds.origin.x + bar_bounds.size.width - gpui::px(8.0),
            bar_bounds.center().y,
        ),
        Modifiers::none(),
    );
    harness.cx.run_until_parked();
    assert_terminal_focused(&mut harness);
    assert!(
        harness.drain().is_empty(),
        "empty tab-bar click must not emit FocusPlacement"
    );

    // 2. Clicking the active tab restores terminal focus and routes typing to the terminal.
    assert_tools_button_keeps_focus(&mut harness);
    harness.click("tab:tab-1");
    assert_terminal_focused(&mut harness);
    let emitted = harness.drain();
    assert!(
        !emitted.iter().any(|input| matches!(
            input,
            ShellInput::Chrome(lattice_deck_model::ChromeInput::FocusPlacement { .. })
        )),
        "clicking active tab must not emit FocusPlacement: {emitted:?}"
    );
    harness.cx.simulate_input("b");
    let expected = key(
        KeyName::Character("b".to_owned()),
        false,
        false,
        false,
        false,
    );
    assert_eq!(
        harness.drain(),
        [viewer(ShellSurface::Main, "terminal", expected)]
    );
}

/// One keystroke as Linux reports it, with the Shift key state that GPUI
/// tracks apart from the keystroke.
fn linux_ctrl(harness: &mut Harness, key: &str, shift_held: bool) {
    let held = Modifiers {
        control: true,
        shift: shift_held,
        ..Modifiers::default()
    };
    harness.cx.simulate_modifiers_change(held);
    harness.cx.simulate_event(KeyDownEvent {
        keystroke: Keystroke {
            modifiers: Modifiers {
                shift: false,
                ..held
            },
            key: key.to_owned(),
            key_char: None,
        },
        is_held: false,
        prefer_character_input: false,
    });
    harness.cx.run_until_parked();
}

#[test]
fn bare_ctrl_on_unshifted_symbols_and_digits_reaches_the_terminal_in_20() {
    let mut harness = focused_terminal();
    let _ = harness.drain();
    set_platform(&mut harness, false);
    for name in ["&", "(", "<", "#", "!", "1"] {
        linux_ctrl(&mut harness, name, false);
        let want = key(
            KeyName::Character(name.to_owned()),
            false,
            true,
            false,
            false,
        );
        assert_eq!(
            harness.drain(),
            [viewer(ShellSurface::Main, "terminal", want)],
            "case={name}"
        );
    }
}

#[test]
fn a_digit_typed_with_shift_is_a_fallback_chord_in_3() {
    let mut harness = focused_terminal();
    let _ = harness.drain();
    set_platform(&mut harness, false);
    linux_ctrl(&mut harness, "1", true);
    assert!(
        matches!(
            harness.drain().as_slice(),
            [ShellInput::Chrome(ChromeInput::SelectWorker(_))]
        ),
        "AZERTY digits need Shift, which GPUI clears from the keystroke"
    );
}

#[test]
fn keys_that_leave_the_frame_unchanged_do_not_redraw_the_deck_in_28() {
    let mut harness = focused_terminal();
    harness.cx.simulate_input("a");
    let _ = harness.drain();
    let (redraw, redraws) = sync_channel(8);
    let view = harness.view.clone();
    let _watch = harness.cx.update(|_, app| {
        app.observe(&view, move |_, _| {
            redraw.try_send(()).expect("few redraws");
        })
    });
    harness.cx.simulate_input("bcd");
    assert_eq!(harness.drain().len(), 3, "case=every_key_delivered");
    assert_eq!(redraws.try_iter().count(), 0, "case=unchanged_frame");
}
