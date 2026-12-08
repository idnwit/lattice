//! Headless run of the pane header's TTY / Visual control (components.md › Segmented
//! control): a press writes the pane's own mode, which the caller keeps across renders.

use std::error::Error;

use lattice_deck_ui::components::Status;
use lattice_deck_ui::workspace::{PaneHeader, pane_header_with_mode};
use nsh_core::element::desktop::window as app_window;
use nsh_core::prelude::*;
use nsh_engine::{App, EngineConfig, Root};
use nsh_testing::Headless;

#[component]
fn ModeHost() -> impl IntoElement {
    app_window().id("main").title("Pane").content(host)
}

fn host() -> View {
    // The caller owns the mode (the pane state); the header only shows and writes it.
    let mode = signal(0_usize);
    let mut header = PaneHeader::new("1.1", Status::Online, "build-01");
    header.agent = Some("claude-code".to_owned());
    view()
        .child(pane_header_with_mode(&header, mode, move |i| mode.set(i)))
        .child(dynamic(move || text(format!("mode {}", mode.get()))))
}

fn start() -> Result<Headless, Box<dyn Error>> {
    let mut config = EngineConfig::new(App::Rust(Root::of::<ModeHost>()));
    config.viewport = nsh_core::Size::new(px(1440.0), px(900.0));
    let mut app = Headless::start(config)?;
    app.first_render()?;
    Ok(app)
}

#[test]
fn pressing_visual_writes_the_panes_mode() -> Result<(), Box<dyn Error>> {
    let mut app = start()?;
    app.wait_for("text:mode 0")?;
    app.press("role:button[Visual]")?;
    app.wait_for("text:mode 1")?;
    app.press("role:button[TTY]")?;
    app.wait_for("text:mode 0")?;
    Ok(())
}
