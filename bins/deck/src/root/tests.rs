//! The deck root: failed panes and tab glyphs (specs/features/workspaces-sessions.md, Behavior 16–17).

use super::pane::{INSTANCE_FAILED, header, notice};
use super::*;
use lattice_deck_ui::workspace::{pane_frame, pane_header};
use nsh_engine::{App as EngineApp, EngineConfig, Root};
use nsh_testing::Headless;

fn terminal() -> App {
    App {
        id: "dev.lattice.terminal".to_owned(),
        name: "Terminal".to_owned(),
    }
}

/// A workspace with one terminal pane whose instance 4 is `failed` in `worker/apps`.
fn failed_ws() -> Workspace {
    let mut w = Workspace::default();
    let pane = w.new_tab(terminal()).unwrap();
    w.created(pane, 4);
    w.instances(&[(4, lattice_app::InstancePhase::Failed)]);
    w
}

/// Behavior 17: error glyph and `instance.failed` on the pane and its tab.
#[test]
fn a_failed_instance_shows_the_error_glyph_and_code() {
    let w = failed_ws();
    let pane = w.tab().unwrap().root.leaves()[0].clone();
    let h = header(&pane, true);
    assert_eq!(h.status, Status::Error);
    assert_eq!(h.note.as_deref(), Some(INSTANCE_FAILED));
    assert_eq!(tab_items(&w)[0].status, Status::Error);
}

/// The failed pane as the deck draws it: header plus body.
#[component]
fn FailedPane() -> impl IntoElement {
    app_window().id("main").content(|| {
        let w = failed_ws();
        let pane = w.tab().unwrap().root.leaves()[0].clone();
        pane_frame("1.1", true)
            .child(pane_header(&header(&pane, true)))
            .child(notice(&pane.content).unwrap_or_else(view))
    })
}

/// Behavior 16–17, headless: the pane stays and says that its instance failed.
#[test]
fn a_failed_instance_pane_renders_its_failed_state() {
    let mut config = EngineConfig::new(EngineApp::Rust(Root::of::<FailedPane>()));
    config.viewport = nsh_core::Size::new(px(1440.0), px(900.0));
    let mut app = Headless::start(config).unwrap();
    app.first_render().unwrap();
    app.wait_for("text:Terminal failed").unwrap();
    app.wait_for("text:instance.failed").unwrap();
}

#[test]
fn tabs_show_their_pane_count_and_an_error_when_a_pane_failed() {
    let mut w = Workspace::default();
    let echo = App {
        id: "dev.lattice.echo".to_owned(),
        name: "Echo".to_owned(),
    };
    let pane = w.new_tab(echo).unwrap();
    w.split(Axis::Row);
    w.failed(pane, "deck.no_worker".to_owned());
    let items = tab_items(&w);
    assert_eq!(items.len(), 1);
    assert_eq!((items[0].name.as_str(), items[0].panes), ("echo", 2));
    assert_eq!(items[0].status, Status::Error);
}
