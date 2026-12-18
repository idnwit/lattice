//! Window-level tests for the design-system-aligned UX improvements:
//! tab `+` placement, worker card, Settings view, and right-click context menu.

use gpui::{Modifiers, MouseButton};

use super::{Harness, ready};
use crate::fixtures::{FIXTURE_PROJECT, IIDS, session_of, tab_of, worker, workspace_of};
use crate::render::TAB_ADD_SCOPE;
use crate::render::chrome::SETTINGS_OPEN_SCOPE;
use crate::render::context_menu::{
    CONTEXT_MENU_DESTRUCTIVE_SELECTOR, CONTEXT_MENU_RENAME_SELECTOR, CONTEXT_MENU_SELECTOR,
};
use crate::render::projects::WORKER_CARD_SELECTOR;
use crate::render::settings::{
    SETTINGS_NO_CONTENT_SELECTOR, SETTINGS_VIEW_SELECTOR, SETTINGS_WORKER_NOTICE_SELECTOR,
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
fn settings_toggles_via_rail_gear_and_chord_and_shows_worker_notice() {
    let mut harness = Harness::new(ready());
    assert!(
        !harness.rendered(SETTINGS_VIEW_SELECTOR),
        "case=settings-initially-closed"
    );
    harness.click(SETTINGS_OPEN_SCOPE);
    assert!(
        harness.rendered(SETTINGS_VIEW_SELECTOR),
        "case=settings-opened-by-gear"
    );
    assert!(
        harness.rendered("chrome:settings-selected"),
        "case=gear-uses-selected-treatment"
    );
    assert!(
        harness.rendered(SETTINGS_NO_CONTENT_SELECTOR),
        "case=appearance-shows-no-content"
    );

    let worker_nav = format!("chrome:settings-nav-worker:{}", worker().as_str());
    harness.click(Box::leak(worker_nav.into_boxed_str()));
    assert!(
        harness.rendered(SETTINGS_WORKER_NOTICE_SELECTOR),
        "case=worker-shows-readonly-notice"
    );
    assert!(
        harness.rendered(SETTINGS_NO_CONTENT_SELECTOR),
        "case=worker-shows-no-content"
    );

    harness.press("cmd-,");
    harness.cx.run_until_parked();
    assert!(
        !harness.rendered(SETTINGS_VIEW_SELECTOR),
        "case=settings-toggled-closed-by-chord"
    );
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
