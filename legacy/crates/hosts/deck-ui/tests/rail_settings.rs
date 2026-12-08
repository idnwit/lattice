//! Headless run of the worker rail: its selected entry and its Settings button
//! (components.md › Worker rail, Interaction states; specs/features/settings.md, rules 17–18).

use std::error::Error;

use lattice_deck_ui::components::{RailItem, Status, rail_settings, worker_rail};
use lattice_deck_ui::tokens::color;
use nsh_core::element::desktop::window as app_window;
use nsh_core::prelude::*;
use nsh_engine::{App, EngineConfig, Root};
use nsh_testing::Headless;

/// A rail with the Settings button; a press counts and makes it active.
#[component]
fn RailHost() -> impl IntoElement {
    app_window().id("main").title("Rail").content(host)
}

fn host() -> View {
    let opens = signal(0u32);
    let rail = vec![
        RailItem {
            mono: "B1".to_owned(),
            status: Some(Status::Online),
            selected: true,
        },
        RailItem {
            mono: "G2".to_owned(),
            status: Some(Status::Offline),
            selected: false,
        },
    ];
    view()
        .flex_1()
        .flex_row()
        .child(dynamic(move || {
            let active = opens.get() > 0;
            worker_rail(&rail, false, |_| {}, || {})
                .child(rail_settings(active, move || opens.update(|n| *n += 1)))
        }))
        .child(dynamic(move || text(format!("opened {}", opens.get()))))
}

fn start() -> Result<Headless, Box<dyn Error>> {
    let mut config = EngineConfig::new(App::Rust(Root::of::<RailHost>()));
    config.viewport = nsh_core::Size::new(px(1440.0), px(900.0));
    let mut app = Headless::start(config)?;
    app.first_render()?;
    Ok(app)
}

/// Rule 17: the gear at the rail bottom opens Settings.
#[test]
fn the_rail_gear_opens_settings() -> Result<(), Box<dyn Error>> {
    let mut app = start()?;
    app.wait_for("text:opened 0")?;
    app.press("role:button[Settings]")?;
    app.wait_for("text:opened 1")?;
    app.press("role:button[Settings]")?;
    app.wait_for("text:opened 2")?;
    Ok(())
}

/// components.md › Interaction states: a selected rail entry rests on `bg/2`, never `bg/3`;
/// the others on `bg/1`.
#[test]
fn the_selected_rail_entry_rests_on_bg2() -> Result<(), Box<dyn Error>> {
    let mut app = start()?;
    app.wait_for("role:tab[B1]")?;
    let bg = |sel: &str| {
        app.screen()
            .view_style(sel)
            .map(|s| s.and_then(|s| s.background_color))
    };
    assert_eq!(bg("role:tab[B1]")?, Some(u32::from(color::BG_2)));
    assert_eq!(bg("role:tab[G2]")?, Some(u32::from(color::BG_1)));
    Ok(())
}
