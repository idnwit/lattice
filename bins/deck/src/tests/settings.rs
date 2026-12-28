//! The app settings page over the real host, terminal package, and file.

use gpui::Modifiers;

use super::*;

const FILE: &str = "app-settings.toml";
const FONT_DOWN: &str = "chrome:app-setting-decrease:dev.lattice.terminal.font_size";
const SPEED_UP: &str = "chrome:app-setting-increase:dev.lattice.terminal.scroll_speed";
const SPEED_RESET: &str = "chrome:app-setting-reset:dev.lattice.terminal.scroll_speed";
const NOT_SAVED: &str = "chrome:app-setting-not-saved";

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx.debug_bounds(selector).expect("rendered");
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

fn page(dir: &std::path::Path) -> VisualTestContext {
    let (deck, _probe) = connect();
    let (_host, mut cx) = open(deck.with_settings_file(dir));
    cx.run_until_parked();
    click(&mut cx, "chrome:settings-open");
    click(&mut cx, "chrome:settings-nav-apps");
    cx
}

fn a11y(cx: &mut VisualTestContext) -> String {
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    cx.update(|window, _| window.debug_a11y_tree_json())
        .unwrap_or_default()
}

#[test]
fn a_change_on_the_page_is_stored_and_read_at_the_next_start() {
    let dir = tempfile::tempdir().expect("temp dir");
    let mut cx = page(dir.path());
    let json = a11y(&mut cx);
    assert!(json.contains("Font size: 13") && json.contains("Scroll speed: 100"));
    click(&mut cx, SPEED_UP);
    click(&mut cx, SPEED_UP);
    click(&mut cx, FONT_DOWN);
    let text = std::fs::read_to_string(dir.path().join(FILE)).expect("stored");
    assert_eq!(
        text,
        "\"dev.lattice.terminal.font_size\" = 12\n\"dev.lattice.terminal.scroll_speed\" = 150\n"
    );
    let mut cx = page(dir.path());
    let json = a11y(&mut cx);
    assert!(json.contains("Font size: 12") && json.contains("Scroll speed: 150"));
    click(&mut cx, SPEED_RESET);
    let text = std::fs::read_to_string(dir.path().join(FILE)).expect("stored");
    assert_eq!(text, "\"dev.lattice.terminal.font_size\" = 12\n");
    assert!(cx.debug_bounds(NOT_SAVED).is_none());
}

#[test]
fn st_61_a_failed_write_keeps_the_change_and_shows_the_error() {
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::create_dir(dir.path().join(FILE)).expect("directory");
    let mut cx = page(dir.path());
    assert!(cx.debug_bounds(NOT_SAVED).is_none());
    click(&mut cx, SPEED_UP);
    assert!(cx.debug_bounds(NOT_SAVED).is_some());
    assert!(a11y(&mut cx).contains("Scroll speed: 125"));
}
