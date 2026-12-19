//! Window-level tests for the design-system-aligned UX improvements:
//! tab `+` placement, worker card, Settings view, and right-click context menu.

use gpui::{Modifiers, MouseButton, OperatingSystem, PlatformInfo, PlatformTarget};

use lattice_deck_model::{ChromeInput, ShellInput, ShellSurface, ViewerInput};
use lattice_input_events::InputEvent;
use lattice_view_tree::{Tone, Widget};

use super::{Harness, chrome, ready};
use crate::fixtures::{
    FIXTURE_PROJECT, Fixture, IIDS, iid, node, session_of, tab_of, terminal_nodes, worker,
    workspace_of,
};
use crate::render::TAB_ADD_SCOPE;
use crate::render::chrome::{
    ADD_WORKER_OPEN_SCOPE, ALL_WORKERS_SCOPE, RAIL_METRICS_SELECTOR, RAIL_SESSIONS_TOGGLE_SCOPE,
    RAIL_WORKERS_TOGGLE_SCOPE, SETTINGS_OPEN_SCOPE, SIDEBAR_TOGGLE_SCOPE,
};
use crate::render::context_menu::{
    CONTEXT_MENU_BACKDROP_SELECTOR, CONTEXT_MENU_DESTRUCTIVE_SELECTOR,
    CONTEXT_MENU_RENAME_SELECTOR, CONTEXT_MENU_SELECTOR, ContextMenuTarget,
};
use crate::render::keyboard_settings::{
    SETTINGS_KEYBOARD_RESET_SCOPE, SETTINGS_KEYBOARD_SUMMARY_SELECTOR,
};
use crate::render::kill_confirm::{
    CANCEL_SCOPE as KILL_CANCEL_SCOPE, CONFIRM_SCOPE as KILL_CONFIRM_SCOPE,
    OVERLAY_SELECTOR as KILL_OVERLAY_SELECTOR,
};
use crate::render::projects::{WORKER_CARD_SELECTOR, WORKER_SETTINGS_OPEN_SCOPE};
use crate::render::settings::{
    SETTINGS_NO_CONTENT_SELECTOR, SETTINGS_VIEW_SELECTOR, SETTINGS_WORKER_NOTICE_SELECTOR,
    WORKER_SETTINGS_VIEW_SELECTOR,
};
use crate::{ChordFallbackConfig, FallbackModifiers};

#[test]
fn tab_add_sits_immediately_after_last_tab_and_worker_card_renders() {
    let mut fixture = ready();
    fixture.ingest_workspace(&workspace_of(vec![session_of(
        "session-1",
        FIXTURE_PROJECT,
        "First",
        vec![tab_of("tab-1", "One", &[("placement-0", IIDS[0])])],
    )]));
    let mut harness = Harness::new(fixture);
    assert!(
        harness.rendered(WORKER_CARD_SELECTOR),
        "case=worker-card-rendered"
    );
    let tab_bounds = harness
        .cx
        .debug_bounds("tab:tab-1")
        .expect("tab-1 is rendered");
    let add_bounds = harness
        .cx
        .debug_bounds(TAB_ADD_SCOPE)
        .expect("tab add is rendered");
    let bar_bounds = harness
        .cx
        .debug_bounds("chrome:tab-bar")
        .expect("tab bar is rendered");
    assert!(
        add_bounds.origin.x >= tab_bounds.right()
            && add_bounds.origin.x <= tab_bounds.right() + gpui::px(8.0),
        "case=tab-add-adjacent-to-last-tab: add={:?} tab={:?}",
        add_bounds,
        tab_bounds
    );
    assert!(
        add_bounds.right() < bar_bounds.right() - gpui::px(32.0),
        "case=tab-add-not-pinned-far-right: add={:?} bar={:?}",
        add_bounds,
        bar_bounds
    );
    assert!(
        !harness.rendered("chrome:worker-card-cpu-fill"),
        "case=missing-cpu-has-no-fill"
    );
    assert!(
        !harness.rendered("chrome:worker-card-mem-fill"),
        "case=missing-mem-has-no-fill"
    );
}

#[test]
fn worker_card_renders_telemetry_fills_when_present() {
    let mut fixture = ready();
    let worker = fixture.model.shell_frame().workers()[0].id().clone();
    fixture.model.set_worker_telemetry(
        &worker,
        lattice_deck_model::WorkerTelemetry::new(Some(4250), Some(7300)),
    );
    let mut harness = Harness::new(fixture);
    assert!(harness.rendered(WORKER_CARD_SELECTOR));
    assert!(
        harness.rendered("chrome:worker-card-cpu-fill"),
        "case=cpu-fill-rendered"
    );
    assert!(
        harness.rendered("chrome:worker-card-mem-fill"),
        "case=mem-fill-rendered"
    );
}

#[test]
fn deck_settings_is_tabless_and_exits_on_worker_click_or_chord() {
    let mut fixture = ready();
    fixture.projects(&[(FIXTURE_PROJECT, "Demo", "/src/api", 1.0)]);
    let mut harness = Harness::new(fixture);
    assert!(!harness.rendered(SETTINGS_VIEW_SELECTOR));
    assert!(!harness.rendered(WORKER_SETTINGS_VIEW_SELECTOR));

    harness.click(SETTINGS_OPEN_SCOPE);
    assert!(harness.rendered(SETTINGS_VIEW_SELECTOR));
    assert!(!harness.rendered("chrome:tab-bar"));
    assert!(!harness.rendered(WORKER_CARD_SELECTOR));
    assert!(harness.rendered("chrome:settings-selected"));
    assert!(
        harness.rendered("chrome:settings-nav-appearance")
            && harness.rendered("chrome:settings-nav-keyboard")
            && harness.rendered("chrome:settings-nav-apps")
    );
    assert!(harness.rendered(SETTINGS_NO_CONTENT_SELECTOR));

    let worker_btn = format!("worker:{}", worker().as_str());
    harness.click(Box::leak(worker_btn.into_boxed_str()));
    assert!(!harness.rendered(SETTINGS_VIEW_SELECTOR));
    assert!(harness.rendered("chrome:tab-bar"));

    harness.press("cmd-,");
    harness.cx.run_until_parked();
    assert!(harness.rendered(SETTINGS_VIEW_SELECTOR));
    harness.press("cmd-,");
    harness.cx.run_until_parked();
    assert!(!harness.rendered(SETTINGS_VIEW_SELECTOR));
}

#[test]
fn worker_settings_opens_from_panel_footer_and_exits_on_session_click() {
    let mut fixture = ready();
    fixture.projects(&[(FIXTURE_PROJECT, "Demo", "/src/api", 1.0)]);
    let mut harness = Harness::new(fixture);
    assert!(harness.rendered(WORKER_SETTINGS_OPEN_SCOPE));

    harness.click(WORKER_SETTINGS_OPEN_SCOPE);
    assert!(harness.rendered(WORKER_SETTINGS_VIEW_SELECTOR));
    assert!(!harness.rendered("chrome:tab-bar"));
    assert!(harness.rendered(WORKER_CARD_SELECTOR));
    assert!(harness.rendered(SETTINGS_WORKER_NOTICE_SELECTOR));
    assert!(harness.rendered(SETTINGS_NO_CONTENT_SELECTOR));

    harness.click("session:session-1");
    assert!(!harness.rendered(WORKER_SETTINGS_VIEW_SELECTOR));
    assert!(harness.rendered("chrome:tab-bar"));
}

fn collapsed_rail_harness() -> Harness {
    let mut fixture = ready();
    fixture.projects(&[(FIXTURE_PROJECT, "Demo", "/src/api", 1.0)]);
    fixture.ingest_workspace(&workspace_of(vec![
        session_of(
            "session-1",
            FIXTURE_PROJECT,
            "api-server",
            vec![tab_of("tab-1", "One", &[("placement-0", IIDS[0])])],
        ),
        session_of(
            "session-2",
            FIXTURE_PROJECT,
            "refactor-auth",
            vec![tab_of("tab-2", "Two", &[("placement-1", IIDS[1])])],
        ),
    ]));
    Harness::new(fixture)
}

#[test]
fn collapsed_rail_toggles_sections_renders_metrics_and_activates_sessions() {
    let mut harness = collapsed_rail_harness();
    assert!(harness.rendered(WORKER_CARD_SELECTOR));
    assert!(harness.rendered(SIDEBAR_TOGGLE_SCOPE));

    harness.click(SIDEBAR_TOGGLE_SCOPE);
    assert!(!harness.rendered(WORKER_CARD_SELECTOR));
    assert!(harness.rendered(RAIL_WORKERS_TOGGLE_SCOPE));
    assert!(harness.rendered(RAIL_METRICS_SELECTOR));
    assert!(harness.rendered(RAIL_SESSIONS_TOGGLE_SCOPE));
    assert!(
        harness.rendered("chrome:rail-session:session-1")
            && harness.rendered("chrome:rail-session:session-2")
    );

    harness.click(RAIL_WORKERS_TOGGLE_SCOPE);
    assert!(!harness.rendered(ALL_WORKERS_SCOPE));
    assert!(!harness.rendered(ADD_WORKER_OPEN_SCOPE));
    let active_worker = format!("worker:{}", worker().as_str());
    assert!(harness.rendered(Box::leak(active_worker.into_boxed_str())));
    harness.click(RAIL_WORKERS_TOGGLE_SCOPE);
    assert!(harness.rendered(ALL_WORKERS_SCOPE));

    harness.click(RAIL_SESSIONS_TOGGLE_SCOPE);
    assert!(harness.rendered("chrome:rail-session:session-1"));
    assert!(!harness.rendered("chrome:rail-session:session-2"));
    harness.click(RAIL_SESSIONS_TOGGLE_SCOPE);
    assert!(harness.rendered("chrome:rail-session:session-2"));

    harness.drain();
    harness.click("chrome:rail-session:session-2");
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::SelectSession {
            worker: worker(),
            session_id: "session-2".to_owned(),
        })]
    );

    harness.click(SIDEBAR_TOGGLE_SCOPE);
    assert!(harness.rendered(WORKER_CARD_SELECTOR));
}

#[test]
fn right_click_on_tab_session_and_project_opens_context_menu() {
    let mut fixture = ready();
    fixture.projects(&[(FIXTURE_PROJECT, "Demo project", "/work/demo", 1.0)]);
    let mut harness = Harness::new(fixture);

    for target in [
        "tab:tab-1",
        "session:session-1",
        "project:5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a",
    ] {
        let bounds = harness
            .cx
            .debug_bounds(target)
            .unwrap_or_else(|| panic!("{target} is rendered"));
        harness
            .cx
            .simulate_mouse_down(bounds.center(), MouseButton::Right, Modifiers::none());
        harness.cx.run_until_parked();
        assert!(
            harness.rendered(CONTEXT_MENU_SELECTOR),
            "case=context-menu-open-for-{target}"
        );
        assert!(
            harness.rendered(CONTEXT_MENU_RENAME_SELECTOR),
            "case=rename-item-for-{target}"
        );
        assert!(
            harness.rendered(CONTEXT_MENU_DESTRUCTIVE_SELECTOR),
            "case=destructive-item-for-{target}"
        );
        harness.press("escape");
        harness.cx.run_until_parked();
        assert!(
            !harness.rendered(CONTEXT_MENU_SELECTOR),
            "case=escape-closes-menu-for-{target}"
        );
    }
}

fn set_linux_platform(harness: &mut Harness) {
    harness.cx.set_platform_info(PlatformInfo {
        os: OperatingSystem::Linux,
        target: PlatformTarget::Native,
    });
}

fn single_tab_linux_harness() -> Harness {
    let mut fixture = ready();
    fixture.ingest_workspace(&workspace_of(vec![session_of(
        "session-1",
        FIXTURE_PROJECT,
        "First",
        vec![tab_of("tab-1", "One", &[("placement-0", IIDS[0])])],
    )]));
    let mut harness = Harness::new(fixture);
    set_linux_platform(&mut harness);
    harness.drain();
    harness
}

fn confirmed_kills(harness: &Harness) -> Vec<String> {
    harness
        .view
        .read_with(&harness.cx, |view, _| view.confirmed_force_kills.clone())
}

#[test]
fn force_kill_tab_chord_requires_explicit_confirmation_and_guards_execution() {
    let mut harness = single_tab_linux_harness();

    harness.press("ctrl-shift-w");
    harness.cx.run_until_parked();
    assert!(!harness.rendered(KILL_OVERLAY_SELECTOR));

    harness.press("ctrl-alt-shift-w");
    harness.cx.run_until_parked();
    assert!(harness.rendered(KILL_OVERLAY_SELECTOR));
    assert!(harness.rendered(KILL_CANCEL_SCOPE));
    assert!(harness.rendered(KILL_CONFIRM_SCOPE));
    assert_eq!(harness.focused_scope().as_deref(), Some(KILL_CANCEL_SCOPE));
    assert!(confirmed_kills(&harness).is_empty());
    assert!(harness.drain().is_empty());

    // Enter on default-focused Cancel dismisses without executing.
    harness.press("enter");
    harness.cx.run_until_parked();
    assert!(!harness.rendered(KILL_OVERLAY_SELECTOR));
    assert!(confirmed_kills(&harness).is_empty());

    // Unguarded confirm_kill_tab without open state is a no-op.
    harness.view.update(&mut harness.cx, |view, cx| {
        view.confirm_kill_tab(cx);
    });
    harness.cx.run_until_parked();
    assert!(confirmed_kills(&harness).is_empty());

    // Super+Shift+W opens confirmation; Escape cancels safely.
    harness.press("cmd-shift-w");
    harness.cx.run_until_parked();
    assert!(harness.rendered(KILL_OVERLAY_SELECTOR));
    harness.press("escape");
    harness.cx.run_until_parked();
    assert!(!harness.rendered(KILL_OVERLAY_SELECTOR));
    assert!(confirmed_kills(&harness).is_empty());

    // Confirming via Force kill executes the guarded path and dismisses cleanly.
    harness.press("ctrl-alt-shift-w");
    harness.cx.run_until_parked();
    harness.click(KILL_CONFIRM_SCOPE);
    assert!(!harness.rendered(KILL_OVERLAY_SELECTOR));
    assert_eq!(confirmed_kills(&harness), vec!["tab-1".to_owned()]);
}

#[test]
fn keyboard_settings_configures_collision_free_fallbacks_and_resets() {
    let mut fixture = ready();
    fixture.ingest_workspace(&workspace_of(vec![session_of(
        "session-1",
        FIXTURE_PROJECT,
        "First",
        vec![tab_of("tab-1", "One", &[("placement-0", IIDS[0])])],
    )]));
    let mut harness = Harness::new(fixture);
    set_linux_platform(&mut harness);

    harness.click(SETTINGS_OPEN_SCOPE);
    harness.click("chrome:settings-nav-keyboard");
    assert!(harness.rendered(SETTINGS_KEYBOARD_SUMMARY_SELECTOR));
    assert!(!harness.rendered(SETTINGS_KEYBOARD_RESET_SCOPE));

    // Clicking the colliding preset (Ctrl+Alt+Shift for unmodified) is disabled and ignored.
    harness.click("chrome:settings-keyboard-unmodified:ctrl-alt-shift");
    assert_eq!(
        harness
            .view
            .read_with(&harness.cx, |view, _| view.chord_fallback()),
        ChordFallbackConfig::default()
    );

    // Choose Ctrl+Alt for unmodified and Alt+Shift for shifted chords.
    harness.click("chrome:settings-keyboard-unmodified:ctrl-alt");
    harness.click("chrome:settings-keyboard-shifted:alt-shift");
    let expected =
        ChordFallbackConfig::try_new(FallbackModifiers::CTRL_ALT, FallbackModifiers::ALT_SHIFT)
            .expect("distinct tiers");
    assert_eq!(
        harness
            .view
            .read_with(&harness.cx, |view, _| view.chord_fallback()),
        expected
    );
    assert!(harness.rendered(SETTINGS_KEYBOARD_RESET_SCOPE));

    // Close settings and verify the new Alt+Shift+W shifted fallback triggers confirmation.
    harness.press("cmd-,");
    harness.cx.run_until_parked();
    assert!(!harness.rendered(SETTINGS_VIEW_SELECTOR));
    harness.press("alt-shift-w");
    harness.cx.run_until_parked();
    assert!(harness.rendered(KILL_OVERLAY_SELECTOR));
    harness.press("escape");
    harness.cx.run_until_parked();
    assert!(!harness.rendered(KILL_OVERLAY_SELECTOR));

    // Reset returns to collision-free defaults.
    harness.click(SETTINGS_OPEN_SCOPE);
    harness.click("chrome:settings-nav-keyboard");
    harness.click(SETTINGS_KEYBOARD_RESET_SCOPE);
    assert_eq!(
        harness
            .view
            .read_with(&harness.cx, |view, _| view.chord_fallback()),
        ChordFallbackConfig::default()
    );
    assert!(!harness.rendered(SETTINGS_KEYBOARD_RESET_SCOPE));
}

#[test]
fn context_menu_clamps_to_bottom_right_viewport() {
    let mut fixture = Fixture::new(&[(0, Some("running"))]);
    fixture.v1_tree(0, terminal_nodes());
    fixture.projects(&[(FIXTURE_PROJECT, "Demo project", "/work/demo", 1.0)]);
    let mut harness = Harness::new(fixture);

    let viewport = harness.cx.update(|window, _| window.viewport_size());
    harness.view.update(&mut harness.cx, |view, cx| {
        view.open_context_menu(
            ContextMenuTarget::Tab {
                title: "Demo".to_owned(),
            },
            gpui::point(
                viewport.width - gpui::px(4.0),
                viewport.height - gpui::px(4.0),
            ),
            cx,
        );
    });
    harness.cx.run_until_parked();
    let menu_bounds = harness
        .cx
        .debug_bounds(CONTEXT_MENU_SELECTOR)
        .expect("context menu renders");
    let pad = gpui::px(crate::tokens::space::SP_2);
    assert!(
        menu_bounds.origin.x >= pad && menu_bounds.origin.y >= pad,
        "menu respects top/left padding: {menu_bounds:?}"
    );
    assert!(
        menu_bounds.right() <= viewport.width && menu_bounds.bottom() <= viewport.height,
        "menu stays inside viewport {viewport:?}: {menu_bounds:?}"
    );
    harness.press("escape");
    harness.cx.run_until_parked();
    assert!(!harness.rendered(CONTEXT_MENU_SELECTOR));
}

#[test]
fn escape_closes_context_menu_and_restores_focus_from_focused_terminal() {
    let mut fixture = Fixture::new(&[(0, Some("running"))]);
    fixture.v1_tree(0, terminal_nodes());
    fixture.projects(&[(FIXTURE_PROJECT, "Demo project", "/work/demo", 1.0)]);
    let mut harness = Harness::new(fixture);

    harness.click("header:placement-0");
    harness.cx.run_until_parked();
    assert!(
        harness
            .focused_scope()
            .is_some_and(|s| s.contains("terminal"))
    );
    let _ = harness.drain();

    for target in [
        "tab:tab-1",
        "session:session-1",
        "project:5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a",
    ] {
        let bounds = harness
            .cx
            .debug_bounds(target)
            .unwrap_or_else(|| panic!("{target} is rendered"));
        harness
            .cx
            .simulate_mouse_down(bounds.center(), MouseButton::Right, Modifiers::none());
        harness.cx.run_until_parked();
        assert!(harness.rendered(CONTEXT_MENU_SELECTOR));
        assert_eq!(
            harness.focused_scope().as_deref(),
            Some(CONTEXT_MENU_BACKDROP_SELECTOR),
            "context menu backdrop captures focus for Escape ({target})"
        );

        harness.press("escape");
        harness.cx.run_until_parked();
        assert!(!harness.rendered(CONTEXT_MENU_SELECTOR));
        assert!(harness.drain().is_empty(), "Escape did not leak ({target})");
        assert!(
            harness
                .focused_scope()
                .is_some_and(|s| s.contains("terminal")),
            "closing context menu restores terminal focus ({target}): {:?}",
            harness.focused_scope()
        );
    }
}

fn files_tools_fixture(row_count: usize) -> Fixture {
    let mut nodes = vec![
        node("root", None, Widget::Column { gap: 2, grow: true }),
        node(
            "@ext/tools",
            Some("root"),
            Widget::Column { gap: 1, grow: true },
        ),
        node(
            "files.header",
            Some("@ext/tools"),
            Widget::Row {
                gap: 2,
                grow: false,
            },
        ),
        node(
            "files.title",
            Some("files.header"),
            Widget::Text {
                text: "Files".to_owned(),
                tone: Tone::Default,
            },
        ),
        node(
            "files.header.spacer",
            Some("files.header"),
            Widget::Row { gap: 0, grow: true },
        ),
        node(
            "files.refresh",
            Some("files.header"),
            Widget::Button {
                label: "Refresh".to_owned(),
                enabled: true,
            },
        ),
        node(
            "files.list",
            Some("@ext/tools"),
            Widget::Column { gap: 1, grow: true },
        ),
    ];
    for idx in 0..row_count {
        nodes.push(node(
            &format!("files.row.{idx}"),
            Some("files.list"),
            Widget::Button {
                label: format!("· file-{idx}.rs"),
                enabled: true,
            },
        ));
    }
    let mut fixture = Fixture::new(&[(0, Some("running"))]);
    fixture.tree(0, nodes);
    fixture
}

#[test]
fn tools_panel_pins_header_bounds_scrolling_list_and_uses_compact_rows() {
    let mut harness = Harness::new(files_tools_fixture(50));

    let refresh_bounds = harness
        .cx
        .debug_bounds("tools:files.refresh")
        .expect("refresh button renders");
    let row0_bounds = harness
        .cx
        .debug_bounds("tools:files.row.0")
        .expect("first file row renders");
    assert_eq!(
        refresh_bounds.size.height,
        gpui::px(crate::tokens::row::ROW_SM),
        "case=refresh-keeps-row-sm"
    );
    assert_eq!(
        row0_bounds.size.height,
        gpui::px(crate::tokens::row::ROW_XS),
        "case=file-row-uses-row-xs"
    );
    assert!(
        row0_bounds.origin.y > refresh_bounds.bottom(),
        "case=header-pinned-above-list: refresh={refresh_bounds:?} row0={row0_bounds:?}"
    );

    harness.drain();
    harness.click("tools:files.row.0");
    assert_eq!(
        harness.drain(),
        [ShellInput::Viewer(ViewerInput::new(
            iid(0),
            ShellSurface::Tools,
            "files.row.0",
            InputEvent::Press,
        ))]
    );
}

#[test]
fn context_menu_exposes_disabled_items_with_awaiting_worker_rpc_reason() {
    let mut fixture = ready();
    fixture.projects(&[(FIXTURE_PROJECT, "Demo project", "/work/demo", 1.0)]);
    let mut harness = Harness::new(fixture);

    let bounds = harness
        .cx
        .debug_bounds("project:5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a")
        .expect("project row renders");
    harness
        .cx
        .simulate_mouse_down(bounds.center(), MouseButton::Right, Modifiers::none());
    harness.cx.run_until_parked();

    let json = harness.a11y_json();
    assert!(
        json.contains("Rename · awaiting worker RPC"),
        "case=rename-reason aria={json}"
    );
    assert!(
        json.contains("Delete · awaiting worker RPC"),
        "case=destructive-reason aria={json}"
    );
}
