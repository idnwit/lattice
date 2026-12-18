//! Window-level tests for the design-system-aligned UX improvements:
//! tab `+` placement, worker card, Settings view, and right-click context menu.

use gpui::{Modifiers, MouseButton};

use lattice_deck_model::ChromeInput;

use super::{Harness, chrome, ready};
use crate::fixtures::{FIXTURE_PROJECT, IIDS, session_of, tab_of, worker, workspace_of};
use crate::render::TAB_ADD_SCOPE;
use crate::render::chrome::{
    ADD_WORKER_OPEN_SCOPE, ALL_WORKERS_SCOPE, RAIL_METRICS_SELECTOR, RAIL_SESSIONS_TOGGLE_SCOPE,
    RAIL_WORKERS_TOGGLE_SCOPE, SETTINGS_OPEN_SCOPE, SIDEBAR_TOGGLE_SCOPE,
};
use crate::render::context_menu::{
    CONTEXT_MENU_DESTRUCTIVE_SELECTOR, CONTEXT_MENU_RENAME_SELECTOR, CONTEXT_MENU_SELECTOR,
};
use crate::render::projects::{WORKER_CARD_SELECTOR, WORKER_SETTINGS_OPEN_SCOPE};
use crate::render::settings::{
    SETTINGS_NO_CONTENT_SELECTOR, SETTINGS_VIEW_SELECTOR, SETTINGS_WORKER_NOTICE_SELECTOR,
    WORKER_SETTINGS_VIEW_SELECTOR,
};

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
