//! Headless runs of the link states: the `stalled` glyph and text, the Link chip, and the
//! Link notice (specs/core/01-connectivity.md › Link states, Input notice; components.md).

#![allow(
    dead_code,
    reason = "the gallery's other roots are exercised in tests/gallery.rs and tests/workspace.rs"
)]

#[path = "gallery/app/mod.rs"]
mod app;

use std::error::Error;
use std::time::Duration;

use app::LinkGallery;
use nsh_core::prelude::px;
use nsh_engine::{App, EngineConfig, Root};
use nsh_testing::Headless;

fn start() -> Result<Headless, Box<dyn Error>> {
    let mut config = EngineConfig::new(App::Rust(Root::of::<LinkGallery>()));
    config.viewport = nsh_core::Size::new(px(1440.0), px(900.0));
    let mut app = Headless::start(config)?;
    app.first_render()?;
    Ok(app)
}

/// The in-flight notice (desktop, canvas frame 7).
const IN_FLIGHT: &str = "stalled · 2 inputs in flight · arrives in order when the link recovers";
/// The lost notice (mobile, "Mobile — Terminal · link stalled → lost").
const LOST: &str = "link lost · 2 inputs not delivered · not resent";

#[test]
fn a_stalled_link_shows_its_text_without_an_rtt() -> Result<(), Box<dyn Error>> {
    let mut app = start()?;
    app.wait_for("role:tab[B1]")?;
    app.wait_for("text:stalled · relay")?;
    app.wait_for("text:build-01 · stalled · relay")?;
    let texts: Vec<String> = app
        .screen()
        .texts()
        .iter()
        .map(|t| (*t).to_owned())
        .collect();
    assert!(
        texts.iter().all(|t| !t.contains("ms")),
        "a stalled link shows no RTT: {texts:?}"
    );
    Ok(())
}

#[test]
fn the_in_flight_notice_has_no_dismiss_and_the_lost_one_does() -> Result<(), Box<dyn Error>> {
    let mut app = start()?;
    app.wait_for(&format!("text:{IN_FLIGHT}"))?;
    app.wait_for(&format!("text:{LOST}"))?;
    app.wait_for("text:git status · cargo build")?;
    let notice = app.screen().count(&format!("label:{IN_FLIGHT}"))?;
    assert!(notice >= 1, "the in-flight notice is found by its label");
    let in_flight = app
        .screen()
        .count(&format!("label:{IN_FLIGHT} >> role:button[Dismiss]"))?;
    assert_eq!(in_flight, 0, "the in-flight notice offers no Dismiss");
    let lost = app
        .screen()
        .count(&format!("role:alert[{LOST}] >> role:button[Dismiss]"))?;
    assert_eq!(lost, 1, "the lost notice offers Dismiss");
    app.press("role:button[Dismiss]")?;
    app.wait_for("text:dismissed 1")?;
    assert!(
        app.wait_for_gone("text:dismissed 0", Duration::from_millis(200))
            .is_ok()
    );
    Ok(())
}

#[test]
fn the_mobile_dismiss_is_a_touch_target() -> Result<(), Box<dyn Error>> {
    // Mobile tap targets are at least 44px (design-change.md › Design invariants).
    let mut app = start()?;
    app.wait_for("role:button[Dismiss]")?;
    let layout = app
        .screen()
        .layout("role:button[Dismiss]")?
        .ok_or("no Dismiss")?;
    let height = layout.bounds.size.height.0;
    assert!(height >= 44.0, "Dismiss is {height}px tall");
    Ok(())
}
