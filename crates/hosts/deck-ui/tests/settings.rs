//! Headless runs of Settings › Connectivity: the Status block, Test relay, the Home relay
//! field, the direct switch and the scope switch (specs/10-settings.md, rules 22–30a;
//! specs/02-connectivity.md › Relay status; components.md › Relay RTT level, Status notice,
//! Test relay result, Settings row).

#![allow(
    dead_code,
    reason = "the gallery's other roots are exercised in tests/gallery.rs and tests/workspace.rs"
)]

#[path = "gallery/app/mod.rs"]
mod app;

use std::error::Error;

use app::SettingsGallery;
use nsh_core::prelude::px;
use nsh_engine::{App, EngineConfig, Root};
use nsh_testing::Headless;

fn start() -> Result<Headless, Box<dyn Error>> {
    let mut config = EngineConfig::new(App::Rust(Root::of::<SettingsGallery>()));
    config.viewport = nsh_core::Size::new(px(1440.0), px(900.0));
    let mut app = Headless::start(config)?;
    app.first_render()?;
    Ok(app)
}

/// The fixture's no-path notice lead (02-connectivity.md, rule 25a; canvas).
const NO_PATH: &str = "No path to this deck.";

#[test]
fn a_registered_relay_shows_its_rows_rtt_level_and_peers() -> Result<(), Box<dyn Error>> {
    let mut app = start()?;
    app.wait_for("text:Connectivity")?;
    app.wait_for("text:registered")?;
    app.wait_for("text:relay.example.com:7400 · 7f3a…c91e")?;
    app.wait_for("text:4s ago")?;
    // The level is named, not only drawn (components.md › Relay RTT level).
    app.wait_for("label:Relay RTT: good, relay rtt · 42ms")?;
    app.wait_for("text:build-01 · direct · 18ms")?;
    app.wait_for("text:< 50ms")?;
    app.wait_for("role:button[Test relay]")?;
    Ok(())
}

#[test]
fn test_relay_shows_testing_then_its_result() -> Result<(), Box<dyn Error>> {
    let mut app = start()?;
    app.press("role:button[Test relay]")?;
    app.wait_for("role:button[Testing…]")?;
    assert_eq!(
        app.screen().count("role:button[Test relay]")?,
        0,
        "one test at a time"
    );
    app.press_key("mod+j")?;
    app.wait_for("text:relay ok · 38ms")?;
    app.wait_for("text:at 10:14:02")?;
    app.wait_for("role:button[Test relay]")?;
    Ok(())
}

#[test]
fn an_invalid_relay_shows_its_code_and_keeps_the_value() -> Result<(), Box<dyn Error>> {
    let mut app = start()?;
    app.type_text("label:Home relay", "X")?;
    app.submit("label:Home relay")?;
    app.wait_for("role:alert")?;
    app.wait_for("text:settings.pattern_mismatch")?;
    // The previous value stays in effect (rule 25); the field keeps what was typed.
    app.wait_for("text:registered")?;
    let typed = app
        .screen()
        .input_text("label:Home relay")?
        .map(str::to_owned);
    assert_eq!(typed.as_deref(), Some("udp://relay.example.com:7400X"));
    Ok(())
}

/// A pin written while the user types (rule 31) changes the Relay id row, not the draft.
#[test]
fn a_pin_written_while_typing_keeps_the_draft() -> Result<(), Box<dyn Error>> {
    let mut app = start()?;
    app.type_text("label:Home relay", "-eu")?;
    app.press_key("mod+p")?;
    app.wait_for("label:Relay id, read-only: 9c2e…41aa")?;
    let typed = app
        .screen()
        .input_text("label:Home relay")?
        .map(str::to_owned);
    assert_eq!(typed.as_deref(), Some("udp://relay.example.com:7400-eu"));
    Ok(())
}

#[test]
fn relay_none_with_direct_off_shows_no_connection() -> Result<(), Box<dyn Error>> {
    let mut app = start()?;
    app.press("role:button[Reset Home relay]")?;
    app.wait_for("text:relay none · direct only")?;
    app.press("role:switch[Upgrade to direct path]")?;
    app.wait_for("text:no connection")?;
    app.wait_for("text:— none")?;
    app.wait_for(&format!("role:alert[{NO_PATH} Relay none and direct off: workers cannot reach it, and links to workers without a relay fail. Set a home relay, or turn Upgrade to direct path on.]"))?;
    app.wait_for("text:modified · default true")?;
    Ok(())
}

#[test]
fn the_scope_switch_changes_the_note_and_the_tags() -> Result<(), Box<dyn Error>> {
    let mut app = start()?;
    app.wait_for("text:Not synced yet")?;
    app.press("role:tab[This deck]")?;
    app.wait_for("text:Overrides User on this deck only")?;
    Ok(())
}
