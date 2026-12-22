//! Window-level tests for the design-system-aligned UX improvements:
//! tab `+` placement, worker card, Settings view, and right-click context menu.

use gpui::{
    Bounds, KeyDownEvent, Keystroke, Modifiers, MouseButton, OperatingSystem, PlatformInfo,
    PlatformTarget, ScaledPixels,
};

use lattice_deck_model::{
    ChromeInput, DestructiveTarget, DiskTelemetry, RenameTarget, ShellInput, ShellSurface,
    ViewerInput, WorkerTelemetry,
};
use lattice_input_events::InputEvent;
use lattice_view_tree::{Tone, TreeRowKind, Widget};

use super::{Harness, chrome, ready, submit};
use crate::fixtures::{
    FIXTURE_PROJECT, Fixture, IIDS, iid, node, projects_node, session_of, tab_of, terminal_nodes,
    worker, workspace_of,
};
use crate::render::TAB_ADD_SCOPE;
use crate::render::chrome::{
    ADD_WORKER_OPEN_SCOPE, ALL_WORKERS_SCOPE, COMMAND_PALETTE_OPEN_SCOPE,
    RAIL_SESSIONS_TOGGLE_SCOPE, RAIL_WORKERS_TOGGLE_SCOPE, SETTINGS_OPEN_SCOPE,
    SIDEBAR_TOGGLE_SCOPE,
};
use crate::render::context_menu::{
    CONTEXT_MENU_BACKDROP_SELECTOR, CONTEXT_MENU_DESTRUCTIVE_SELECTOR,
    CONTEXT_MENU_RENAME_SELECTOR, CONTEXT_MENU_SELECTOR, ContextMenuTarget,
};
use crate::render::destructive_confirm::{
    BACKDROP_SELECTOR as DESTRUCTIVE_BACKDROP_SELECTOR, CANCEL_SCOPE as DESTRUCTIVE_CANCEL_SCOPE,
    CLOSE_SCOPE as DESTRUCTIVE_CLOSE_SCOPE, CONFIRM_SCOPE as DESTRUCTIVE_CONFIRM_SCOPE,
    OVERLAY_SELECTOR as DESTRUCTIVE_OVERLAY_SELECTOR,
    STATUS_SELECTOR as DESTRUCTIVE_STATUS_SELECTOR,
};
use crate::render::keyboard_settings::{
    SETTINGS_KEYBOARD_RESET_SCOPE, SETTINGS_KEYBOARD_SUMMARY_SELECTOR,
};
use crate::render::kill_confirm::{
    CANCEL_SCOPE as KILL_CANCEL_SCOPE, CONFIRM_SCOPE as KILL_CONFIRM_SCOPE,
    OVERLAY_SELECTOR as KILL_OVERLAY_SELECTOR,
};
use crate::render::projects::{WORKER_CARD_SELECTOR, WORKER_SETTINGS_OPEN_SCOPE};
use crate::render::rename::{
    BACKDROP_SELECTOR as RENAME_BACKDROP_SELECTOR, CANCEL_SCOPE as RENAME_CANCEL_SCOPE,
    CLOSE_SCOPE as RENAME_CLOSE_SCOPE, FIELD_SCOPE as RENAME_FIELD_SCOPE,
    FIELD_SELECTOR as RENAME_FIELD_SELECTOR, OVERLAY_SELECTOR as RENAME_OVERLAY_SELECTOR,
    STATUS_SELECTOR as RENAME_STATUS_SELECTOR, SUBMIT_SCOPE as RENAME_SUBMIT_SCOPE,
};
use crate::render::settings::{
    SETTINGS_NO_CONTENT_SELECTOR, SETTINGS_VIEW_SELECTOR, SETTINGS_WORKER_NOTICE_SELECTOR,
    WORKER_SETTINGS_VIEW_SELECTOR,
};
use crate::render::worker_stats::{
    RAIL_METRICS_SELECTOR, STATS_CARET_SELECTOR, STATS_DISKS_SELECTOR, STATS_TOGGLE_SCOPE,
    STATS_TRUNCATED_SELECTOR,
};
use crate::tokens::{color, opacity, row, space};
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
}

fn stats_harness(telemetry: WorkerTelemetry) -> Harness {
    let mut fixture = ready();
    let worker = fixture.model.shell_frame().workers()[0].id().clone();
    fixture.model.set_worker_telemetry(&worker, telemetry);
    Harness::new(fixture)
}

fn disk(mount: &str, used_bp: Option<u16>) -> DiskTelemetry {
    DiskTelemetry::new(mount.to_owned(), used_bp)
}

#[test]
fn worker_stats_marks_levels_by_shape_wstat_24() {
    let telemetry = WorkerTelemetry::new(Some(4_250), Some(8_800))
        .with_disks(vec![disk("/", Some(9_500))], false);
    let mut harness = stats_harness(telemetry);
    assert!(harness.rendered("chrome:worker-stats-mem-high"));
    assert!(harness.rendered("chrome:worker-stats-disk-critical"));
    assert!(
        !harness.rendered("chrome:worker-stats-cpu-high")
            && !harness.rendered("chrome:worker-stats-cpu-critical"),
        "case=normal-has-no-mark"
    );
    harness.click(SIDEBAR_TOGGLE_SCOPE);
    assert!(harness.rendered("chrome:rail-metrics-mem-high"));
    assert!(harness.rendered("chrome:rail-metrics-disk-critical"));
}

#[test]
fn worker_stats_expands_to_one_row_per_mount_wstat_26_27() {
    let disks = vec![
        disk("/", Some(4_800)),
        disk("/data", Some(9_900)),
        disk("/gone", None),
    ];
    let mut harness = stats_harness(WorkerTelemetry::empty().with_disks(disks, true));
    assert!(
        !harness.rendered(STATS_DISKS_SELECTOR),
        "case=starts-collapsed"
    );

    harness.click(STATS_TOGGLE_SCOPE);
    for row in 0..3 {
        let selector = format!("chrome:worker-stats-disk-{row}");
        assert!(
            harness.rendered(Box::leak(selector.into_boxed_str())),
            "case={row}"
        );
    }
    assert!(harness.rendered("chrome:worker-stats-disk-1-critical"));
    assert!(harness.rendered(STATS_TRUNCATED_SELECTOR));

    harness.press("enter");
    assert!(
        !harness.rendered(STATS_DISKS_SELECTOR),
        "case=keyboard-collapses"
    );
}

#[test]
fn worker_stats_stays_inside_the_card_at_full_load() {
    let long = "/very/long/mount/path".repeat(8);
    let disks = std::iter::once(disk("/", Some(10_000)))
        .chain((0..40).map(|_| disk(&long, Some(10_000))))
        .collect();
    let telemetry = WorkerTelemetry::new(Some(10_000), Some(10_000)).with_disks(disks, false);
    let mut harness = stats_harness(telemetry);
    harness.click(STATS_TOGGLE_SCOPE);
    let mut bounds = |selector| harness.cx.debug_bounds(selector).expect("rendered");
    let card = bounds(WORKER_CARD_SELECTOR);
    let inner_right = card.right() - gpui::px(space::SP_3);
    for selector in [STATS_CARET_SELECTOR, "chrome:worker-stats-disk-1"] {
        let right = bounds(selector).right();
        assert!(
            right <= inner_right,
            "case={selector}: {right:?} > {inner_right:?}"
        );
    }
    let list = bounds(STATS_DISKS_SELECTOR);
    assert!(
        list.size.height <= gpui::px(row::ROW_XS * 8.0),
        "case=long-list-scrolls: {list:?}"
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
                id: "tab-1".to_owned(),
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

fn files_tree_row(idx: usize) -> lattice_view_tree::ViewNode {
    let (label, depth, kind, selected, dirty) = match idx {
        0 => (
            "src".to_owned(),
            0,
            TreeRowKind::Dir { expanded: true },
            false,
            false,
        ),
        1 => ("lib.rs".to_owned(), 1, TreeRowKind::File, true, true),
        2 => ("link".to_owned(), 1, TreeRowKind::Symlink, false, false),
        _ => (format!("file-{idx}.rs"), 0, TreeRowKind::File, false, false),
    };
    node(
        &format!("files.row.{idx}"),
        Some("files.list"),
        Widget::TreeRow {
            label,
            depth,
            kind,
            selected,
            dirty,
            enabled: true,
        },
    )
}

fn files_tools_fixture(row_count: usize) -> Fixture {
    let mut nodes = vec![
        node("root", None, Widget::Column { gap: 2, grow: true }),
        node(
            "@ext/tools",
            Some("root"),
            Widget::Column { gap: 0, grow: true },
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
                label: "↻".to_owned(),
                enabled: true,
            },
        ),
        node(
            "files.list",
            Some("@ext/tools"),
            Widget::Column { gap: 0, grow: true },
        ),
    ];
    nodes.extend((0..row_count).map(files_tree_row));
    let mut fixture = Fixture::new(&[(0, Some("running"))]);
    fixture.v1_tree(0, nodes);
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
        .expect("first tree row renders");
    let row0_label = harness
        .cx
        .debug_bounds("tools:files.row.0:label")
        .expect("first tree row label renders");
    let row1_label = harness
        .cx
        .debug_bounds("tools:files.row.1:label")
        .expect("nested tree row label renders");
    assert_eq!(
        refresh_bounds.size.height,
        gpui::px(crate::tokens::row::ROW_XS),
        "case=refresh-uses-row-xs"
    );
    assert_eq!(
        refresh_bounds.size.width,
        gpui::px(crate::tokens::row::ROW_XS),
        "case=refresh-is-square"
    );
    assert_eq!(
        row0_bounds.size.height,
        gpui::px(crate::tokens::row::ROW_XS),
        "case=tree-row-uses-row-xs"
    );
    assert!(
        row0_bounds.origin.y > refresh_bounds.bottom(),
        "case=header-pinned-above-list: refresh={refresh_bounds:?} row0={row0_bounds:?}"
    );
    assert_eq!(
        row1_label.origin.x - row0_label.origin.x,
        gpui::px(crate::tokens::space::SP_3),
        "case=nested-depth-indents-by-sp-3: row0={row0_label:?} row1={row1_label:?}"
    );

    harness.drain();
    harness.click("tools:files.row.1");
    assert_eq!(
        harness.drain(),
        [ShellInput::Viewer(ViewerInput::new(
            iid(0),
            ShellSurface::Tools,
            "files.row.1",
            InputEvent::Press,
        ))]
    );
}

fn right_click(harness: &mut Harness, selector: &'static str) {
    let bounds = harness
        .cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is rendered"));
    harness
        .cx
        .simulate_mouse_down(bounds.center(), MouseButton::Right, Modifiers::none());
    harness.cx.run_until_parked();
}

#[test]
fn context_menu_opens_enabled_actions_only_for_confirmed_rows() {
    let mut fixture = ready();
    fixture.projects(&[(FIXTURE_PROJECT, "Demo project", "/work/demo", 1.0)]);
    let mut harness = Harness::new(fixture);

    for (target, destructive_label) in [
        ("tab:tab-1", "Close"),
        ("session:session-1", "Kill session"),
        ("project:5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a", "Delete"),
    ] {
        right_click(&mut harness, target);
        assert!(harness.rendered(CONTEXT_MENU_SELECTOR), "case={target}");
        let json = harness.a11y_json();
        assert!(
            !json.contains("awaiting worker RPC"),
            "case=no-disabled-reason-{target} aria={json}"
        );
        assert!(
            json.contains("\"Rename\""),
            "case=enabled-rename-{target} aria={json}"
        );
        assert!(
            json.contains(&format!("\"{destructive_label}\"")),
            "case=enabled-destructive-{target} aria={json}"
        );
        harness.press("escape");
        harness.cx.run_until_parked();
        assert!(!harness.rendered(CONTEXT_MENU_SELECTOR));
    }

    // PSA-2: synthetic project rows of absent `/projects` records expose no context menu.
    let mut synthetic_fixture = ready();
    synthetic_fixture.projects(&[(
        "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        "Beta",
        "/work/beta",
        2.0,
    )]);
    let mut synthetic_harness = Harness::new(synthetic_fixture);
    right_click(
        &mut synthetic_harness,
        "project:5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a",
    );
    assert!(
        !synthetic_harness.rendered(CONTEXT_MENU_SELECTOR),
        "case=synthetic-project-has-no-context-menu"
    );
}

fn project_ready_harness() -> Harness {
    let mut fixture = ready();
    fixture.projects(&[(FIXTURE_PROJECT, "Demo project", "/work/demo", 1.0)]);
    let harness = Harness::new(fixture);
    harness.drain();
    harness
}

fn verify_rename_target(
    harness: &mut Harness,
    row_selector: &'static str,
    target: &RenameTarget,
    edited: &str,
    error_code: &'static str,
) {
    right_click(harness, row_selector);
    harness.click(CONTEXT_MENU_RENAME_SELECTOR);
    assert!(!harness.rendered(CONTEXT_MENU_SELECTOR));
    assert!(harness.rendered(RENAME_OVERLAY_SELECTOR));
    assert!(harness.rendered(RENAME_FIELD_SELECTOR));
    assert_eq!(harness.focused_scope().as_deref(), Some(RENAME_FIELD_SCOPE));
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::OpenRename(target.clone()))],
        "case=open-rename-{row_selector}"
    );
    harness.cx.simulate_input(" v2");
    harness.cx.simulate_keystrokes("enter");
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::SubmitRename {
            name: edited.to_owned(),
        })],
        "case=submit-rename-{row_selector}"
    );
    assert!(harness.rendered(RENAME_STATUS_SELECTOR));
    harness.cx.simulate_keystrokes("enter");
    assert!(
        harness.drain().is_empty(),
        "case=pending-blocks-{row_selector}"
    );

    harness.model.update(&mut harness.cx, |model, _| {
        model.report_rename_error(&worker(), target, error_code);
    });
    harness.sync();
    assert!(harness.rendered(RENAME_OVERLAY_SELECTOR));
    assert!(harness.rendered(RENAME_STATUS_SELECTOR));
    assert!(
        harness
            .a11y_json()
            .contains(&format!("failed · {error_code}"))
    );
    harness.click(RENAME_SUBMIT_SCOPE);
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::SubmitRename {
            name: edited.to_owned(),
        })],
        "case=draft-kept-{row_selector}"
    );
    harness.press("escape");
    harness.cx.run_until_parked();
    assert_eq!(harness.drain(), [chrome(ChromeInput::CloseRename)]);
    assert!(!harness.rendered(RENAME_OVERLAY_SELECTOR));
}

#[test]
fn rename_dialog_prefills_edits_submits_and_retains_draft_on_error() {
    let mut harness = project_ready_harness();
    for (row_selector, target, edited, code) in [
        (
            "project:5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a",
            RenameTarget::Project {
                id: FIXTURE_PROJECT.to_owned(),
            },
            "Demo project v2",
            "project.duplicate_name",
        ),
        (
            "session:session-1",
            RenameTarget::Session {
                id: "session-1".to_owned(),
            },
            "Session v2",
            "session.unknown_session",
        ),
        (
            "tab:tab-1",
            RenameTarget::Tab {
                id: "tab-1".to_owned(),
            },
            "Demo v2",
            "tab.unknown_tab",
        ),
    ] {
        verify_rename_target(&mut harness, row_selector, &target, edited, code);
    }
}

#[test]
fn rename_dialog_traps_tab_and_closes_on_cancel_or_backdrop() {
    let mut harness = project_ready_harness();
    right_click(&mut harness, "tab:tab-1");
    harness.click(CONTEXT_MENU_RENAME_SELECTOR);
    harness.drain();
    for expected in [
        RENAME_CANCEL_SCOPE,
        RENAME_SUBMIT_SCOPE,
        RENAME_CLOSE_SCOPE,
        RENAME_FIELD_SCOPE,
    ] {
        harness.cx.simulate_keystrokes("tab");
        assert_eq!(harness.focused_scope().as_deref(), Some(expected));
    }
    harness.click(RENAME_CANCEL_SCOPE);
    assert_eq!(harness.drain(), [chrome(ChromeInput::CloseRename)]);
    assert!(!harness.rendered(RENAME_OVERLAY_SELECTOR));

    right_click(&mut harness, "tab:tab-1");
    harness.click(CONTEXT_MENU_RENAME_SELECTOR);
    harness.drain();
    let backdrop = harness
        .cx
        .debug_bounds(RENAME_BACKDROP_SELECTOR)
        .expect("backdrop renders");
    let corner = gpui::point(
        backdrop.origin.x + gpui::px(4.0),
        backdrop.origin.y + gpui::px(4.0),
    );
    harness.cx.simulate_click(corner, Modifiers::none());
    harness.cx.run_until_parked();
    assert_eq!(harness.drain(), [chrome(ChromeInput::CloseRename)]);
    assert!(!harness.rendered(RENAME_OVERLAY_SELECTOR));
}

fn verify_destructive_target(
    harness: &mut Harness,
    row_selector: &'static str,
    target: &DestructiveTarget,
    heading: &str,
    label: &str,
    error_code: &'static str,
) {
    right_click(harness, row_selector);
    harness.click(CONTEXT_MENU_DESTRUCTIVE_SELECTOR);
    assert!(!harness.rendered(CONTEXT_MENU_SELECTOR));
    assert!(harness.rendered(DESTRUCTIVE_OVERLAY_SELECTOR));
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(DESTRUCTIVE_CANCEL_SCOPE)
    );
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::OpenDestructiveConfirm(target.clone()))],
        "case=open-destructive-{row_selector}"
    );
    let json = harness.a11y_json();
    assert!(
        json.contains(heading) && json.contains(label),
        "aria={json}"
    );
    for expected in [
        DESTRUCTIVE_CONFIRM_SCOPE,
        DESTRUCTIVE_CLOSE_SCOPE,
        DESTRUCTIVE_CANCEL_SCOPE,
    ] {
        harness.cx.simulate_keystrokes("tab");
        assert_eq!(harness.focused_scope().as_deref(), Some(expected));
    }
    harness.click(DESTRUCTIVE_CONFIRM_SCOPE);
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::SubmitDestructiveConfirm)]
    );
    assert!(harness.rendered(DESTRUCTIVE_STATUS_SELECTOR));
    harness.click(DESTRUCTIVE_CONFIRM_SCOPE);
    assert!(harness.drain().is_empty());

    harness.model.update(&mut harness.cx, |model, _| {
        model.report_destructive_error(&worker(), target, error_code);
    });
    harness.sync();
    assert!(harness.rendered(DESTRUCTIVE_OVERLAY_SELECTOR));
    assert!(harness.rendered(DESTRUCTIVE_STATUS_SELECTOR));
    assert!(
        harness
            .a11y_json()
            .contains(&format!("failed · {error_code}"))
    );
    harness.press("escape");
    harness.cx.run_until_parked();
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::CloseDestructiveConfirm)]
    );
    assert!(!harness.rendered(DESTRUCTIVE_OVERLAY_SELECTOR));
}

#[test]
fn destructive_confirm_dialog_opens_submits_shows_error_and_cancels() {
    let mut harness = project_ready_harness();
    for (row_selector, target, heading, label, code) in [
        (
            "project:5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a",
            DestructiveTarget::Project {
                id: FIXTURE_PROJECT.to_owned(),
            },
            "Delete project",
            "Demo project",
            "project.has_sessions",
        ),
        (
            "session:session-1",
            DestructiveTarget::Session {
                id: "session-1".to_owned(),
            },
            "Kill session",
            "Session",
            "session.unknown_session",
        ),
        (
            "tab:tab-1",
            DestructiveTarget::Tab {
                id: "tab-1".to_owned(),
            },
            "Close tab",
            "Demo",
            "tab.unknown_tab",
        ),
    ] {
        verify_destructive_target(&mut harness, row_selector, &target, heading, label, code);
    }
}

#[test]
fn destructive_confirm_closes_on_backdrop_click_and_sync_removal() {
    let mut harness = project_ready_harness();
    right_click(&mut harness, "project:5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a");
    harness.click(CONTEXT_MENU_DESTRUCTIVE_SELECTOR);
    harness.drain();
    let backdrop = harness
        .cx
        .debug_bounds(DESTRUCTIVE_BACKDROP_SELECTOR)
        .expect("backdrop renders");
    let corner = gpui::point(
        backdrop.origin.x + gpui::px(4.0),
        backdrop.origin.y + gpui::px(4.0),
    );
    harness.cx.simulate_click(corner, Modifiers::none());
    harness.cx.run_until_parked();
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::CloseDestructiveConfirm)]
    );
    assert!(!harness.rendered(DESTRUCTIVE_OVERLAY_SELECTOR));

    right_click(&mut harness, "project:5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a");
    harness.click(CONTEXT_MENU_DESTRUCTIVE_SELECTOR);
    harness.click(DESTRUCTIVE_CONFIRM_SCOPE);
    harness.model.update(&mut harness.cx, |model, _| {
        let w = worker();
        model
            .ingest_projects(&w, &projects_node(&[]))
            .expect("empty projects");
        model.report_destructive_succeeded(
            &w,
            &DestructiveTarget::Project {
                id: FIXTURE_PROJECT.to_owned(),
            },
        );
    });
    harness.sync();
    assert!(!harness.rendered(DESTRUCTIVE_OVERLAY_SELECTOR));
}

#[test]
fn rename_and_destructive_dialogs_contain_focus_from_focused_terminal() {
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
    harness.drain();

    // Open Rename from focused terminal -> typing stays in rename field -> Escape restores terminal focus.
    right_click(&mut harness, "tab:tab-1");
    harness.click(CONTEXT_MENU_RENAME_SELECTOR);
    assert_eq!(harness.focused_scope().as_deref(), Some(RENAME_FIELD_SCOPE));
    harness.drain();
    harness.cx.simulate_input("x");
    assert!(
        harness.drain().is_empty(),
        "typing in rename field never leaks to terminal"
    );
    harness.press("escape");
    harness.cx.run_until_parked();
    assert!(!harness.rendered(RENAME_OVERLAY_SELECTOR));
    assert!(
        harness
            .focused_scope()
            .is_some_and(|s| s.contains("terminal")),
        "closing rename restores terminal focus: {:?}",
        harness.focused_scope()
    );

    // Open Destructive confirm from focused terminal -> Cancel restores terminal focus.
    right_click(&mut harness, "tab:tab-1");
    harness.click(CONTEXT_MENU_DESTRUCTIVE_SELECTOR);
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(DESTRUCTIVE_CANCEL_SCOPE)
    );
    harness.click(DESTRUCTIVE_CANCEL_SCOPE);
    assert!(!harness.rendered(DESTRUCTIVE_OVERLAY_SELECTOR));
    assert!(
        harness
            .focused_scope()
            .is_some_and(|s| s.contains("terminal")),
        "closing destructive confirm restores terminal focus: {:?}",
        harness.focused_scope()
    );
}

fn open_keyboard_settings(harness: &mut Harness) {
    harness.click(SETTINGS_OPEN_SCOPE);
    harness.click("chrome:settings-nav-keyboard");
}

fn set_mac_platform(harness: &mut Harness) {
    harness.cx.set_platform_info(PlatformInfo {
        os: OperatingSystem::Mac,
        target: PlatformTarget::Native,
    });
    harness.sync();
}

/// The title-bar search entry's scaled bounds and the quads painted within it.
fn search_entry_quads(harness: &mut Harness) -> (Bounds<ScaledPixels>, Vec<gpui::Quad>) {
    let entry = harness
        .cx
        .debug_bounds(COMMAND_PALETTE_OPEN_SCOPE)
        .expect("search entry is rendered");
    harness.cx.update(|window, _| {
        let entry = entry.scale(window.scale_factor());
        let inside = |quad: &gpui::Quad| {
            let (inner, end) = (quad.bounds, quad.bounds.bottom_right());
            inner.origin.x >= entry.origin.x
                && inner.origin.y >= entry.origin.y
                && end.x <= entry.bottom_right().x
                && end.y <= entry.bottom_right().y
        };
        let quads = window.painted_quads().into_iter().filter(inside).collect();
        (entry, quads)
    })
}

#[test]
fn unbuilt_search_entry_is_disabled_and_shows_no_chord_in_25() {
    for mac in [true, false] {
        let mut harness = single_tab_linux_harness();
        if mac {
            set_mac_platform(&mut harness);
        }
        let json = harness.a11y_json();
        assert!(
            json.contains("Search commands (not yet available)"),
            "case=mac:{mac} aria={json}"
        );
        let (entry, quads) = search_entry_quads(&mut harness);
        assert!(
            quads.iter().all(|quad| quad.bounds == entry),
            "case=mac:{mac} no chord chip"
        );
        let fill = gpui::Background::from(color::BG_2).opacity(opacity::DISABLED_OPACITY);
        assert!(
            quads.iter().any(|quad| quad.background == fill),
            "case=mac:{mac} dimmed"
        );
        harness.click(COMMAND_PALETTE_OPEN_SCOPE);
        assert!(harness.drain().is_empty(), "case=mac:{mac} click-is-inert");
    }
}

#[test]
fn chord_in_a_text_field_runs_the_chord_and_types_nothing_in_9() {
    let mut harness = single_tab_linux_harness();
    let config =
        ChordFallbackConfig::try_new(FallbackModifiers::ALT_SHIFT, FallbackModifiers::CTRL_ALT)
            .expect("distinct tiers");
    harness.view.update(&mut harness.cx, |view, cx| {
        view.set_chord_fallback(config, cx);
    });
    harness.click("main:field");
    harness.drain();
    harness.cx.simulate_event(KeyDownEvent {
        keystroke: Keystroke {
            modifiers: Modifiers {
                alt: true,
                shift: true,
                ..Modifiers::default()
            },
            key: "b".to_owned(),
            key_char: Some("B".to_owned()),
        },
        is_held: false,
        prefer_character_input: false,
    });
    harness.cx.run_until_parked();
    assert!(
        harness.rendered(RAIL_WORKERS_TOGGLE_SCOPE),
        "case=chord-ran"
    );
    harness.click("main:field");
    harness.drain();
    harness.press("enter");
    assert_eq!(harness.drain(), [submit("")], "case=nothing-typed");
}

#[test]
fn keyboard_settings_hints_list_only_working_chords_in_24() {
    let custom =
        ChordFallbackConfig::try_new(FallbackModifiers::CTRL_ALT, FallbackModifiers::ALT_SHIFT)
            .expect("distinct tiers");
    let cases = [
        (
            "mac",
            true,
            None,
            [
                "⌘1–9 · ⌘B · ⌘, · ⌘T",
                "⌘⇧W",
                "Force kill tab: ⌘⇧W · New tab: ⌘T",
            ],
        ),
        (
            "linux-default",
            false,
            None,
            [
                "Ctrl+Shift+1–9 · Ctrl+Shift+B · Ctrl+Shift+, · Ctrl+Shift+T",
                "Ctrl+Alt+Shift+W",
                "Force kill tab: Ctrl+Alt+Shift+W · New tab: Ctrl+Shift+T",
            ],
        ),
        (
            "linux-custom",
            false,
            Some(custom),
            [
                "Ctrl+Alt+1–9 · Ctrl+Alt+B · Ctrl+Alt+, · Ctrl+Alt+T",
                "Alt+Shift+W",
                "Force kill tab: Alt+Shift+W · New tab: Ctrl+Alt+T",
            ],
        ),
    ];
    for (case, mac, config, expected) in cases {
        let mut harness = single_tab_linux_harness();
        if mac {
            set_mac_platform(&mut harness);
        }
        if let Some(config) = config {
            harness.view.update(&mut harness.cx, |view, cx| {
                view.set_chord_fallback(config, cx);
            });
        }
        open_keyboard_settings(&mut harness);
        let json = harness.a11y_json();
        for text in expected {
            assert!(
                json.contains(&format!("\"{text}\"")),
                "case={case} missing {text} aria={json}"
            );
        }
        for unbuilt in ["Close pane", "New session", "⌘K", "+K", "⌘D", "+D"] {
            assert!(!json.contains(unbuilt), "case={case} {unbuilt} aria={json}");
        }
    }
}
