//! Headless runs of Settings › Connectivity: the direct switch and the scope switch
//! (specs/features/settings.md, rules 22–25, Connectivity (deck); D66).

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

/// The fixture's failed direct write message.
const PARSE: &str = "deck/settings.toml is not TOML. Not saved.";

/// D66, rule 30: the page has the Path row only: no Home relay, no Relay id, no `Re-pin`, no
/// Status block, no `Test relay`.
#[test]
fn the_page_has_the_direct_switch_and_no_relay_rows() -> Result<(), Box<dyn Error>> {
    let mut app = start()?;
    app.wait_for("text:Connectivity")?;
    app.wait_for("role:switch[Upgrade to direct path]")?;
    for gone in [
        "label:Home relay",
        "role:button[Test relay]",
        "role:button[Re-pin]",
        "text:Relay id",
        "text:Registration",
    ] {
        assert_eq!(app.screen().count(gone)?, 0, "case={gone}");
    }
    Ok(())
}

#[test]
fn the_direct_switch_turns_off_with_its_modified_tag() -> Result<(), Box<dyn Error>> {
    let mut app = start()?;
    app.press("role:switch[Upgrade to direct path]")?;
    app.wait_for("text:modified · default true")?;
    app.press("role:button[Reset Upgrade to direct path]")?;
    app.wait_for_gone(
        "text:modified · default true",
        std::time::Duration::from_secs(2),
    )?;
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

/// Rule 25: a failed direct write shows under the switch.
#[test]
fn a_failed_write_shows_under_its_row() -> Result<(), Box<dyn Error>> {
    let mut app = start()?;
    app.press_key("mod+e")?;
    app.press("role:switch[Upgrade to direct path]")?;
    app.wait_for(&format!("role:alert[settings.parse {PARSE}]"))?;
    assert_eq!(app.screen().count("role:alert")?, 1);
    Ok(())
}
