//! Headless runs of the Add worker dialog (patterns.md › Add worker; specs/core/01-connectivity.md,
//! UI; D66): a paste field, `Add`, and a status line.

use std::error::Error;
use std::rc::Rc;
use std::time::Duration;

use lattice_deck_ui::components::{
    AddWorker, AddWorkerActions, RailItem, Status, add_worker_dialog, worker_rail,
};
use nsh_core::element::desktop::window as app_window;
use nsh_core::prelude::*;
use nsh_engine::{App, EngineConfig, Root};
use nsh_testing::Headless;

/// A rail and the dialog it opens. `Add` shows `pairing…`; pasting `denied` then `Add` shows
/// the worker's refusal; anything else pairs. `count` shows the `Add` presses.
#[component]
fn DialogHost() -> impl IntoElement {
    app_window().id("main").title("Add worker").content(host)
}

fn host() -> View {
    let open = signal(false);
    let added = signal(Vec::<String>::new());
    let status = signal(None::<(Status, String)>);
    let draft = signal(String::new());
    let actions = AddWorkerActions {
        on_add: Rc::new(move |text: String| {
            added.update(|a| a.push(text.clone()));
            status.set(Some(if text == "denied" {
                (Status::Error, "pair.denied".to_owned())
            } else {
                (Status::Online, "paired · build-01".to_owned())
            }));
        }),
        on_close: Rc::new(move || open.set(false)),
    };
    let rail = vec![RailItem {
        mono: "B1".to_owned(),
        status: Some(Status::Online),
        selected: true,
    }];
    view()
        .flex_1()
        .flex_row()
        .relative()
        .child(worker_rail(&rail, false, |_| {}, move || open.set(true)))
        .child(dynamic(move || {
            text(format!("added {}", added.with(|a| a.join(","))))
        }))
        .child(dynamic(move || {
            open.get().then(|| {
                let dialog = AddWorker {
                    status: status.get(),
                };
                add_worker_dialog(&dialog, &actions, draft)
            })
        }))
}

fn start() -> Result<Headless, Box<dyn Error>> {
    let mut config = EngineConfig::new(App::Rust(Root::of::<DialogHost>()));
    config.viewport = nsh_core::Size::new(px(1440.0), px(900.0));
    let mut app = Headless::start(config)?;
    app.first_render()?;
    Ok(app)
}

#[test]
fn plus_on_the_rail_opens_add_worker_and_escape_closes_it() -> Result<(), Box<dyn Error>> {
    let mut app = start()?;
    app.wait_for("role:tab[B1]")?;
    app.press("role:button[Add worker]")?;
    app.wait_for("role:dialog[Add worker]")?;
    app.wait_for("role:button[Add]")?;
    app.wait_for("label:Connect info")?;
    // No code to copy, no New invite (D66).
    assert_eq!(app.screen().count("role:button[Copy]")?, 0);
    assert_eq!(app.screen().count("role:button[New invite]")?, 0);
    app.press_key("escape")?;
    app.wait_for_gone("role:dialog[Add worker]", Duration::from_secs(2))?;
    Ok(())
}

/// `Add` sends the pasted text, and the status shows the result.
#[test]
fn add_sends_the_pasted_text_and_shows_the_status() -> Result<(), Box<dyn Error>> {
    let mut app = start()?;
    app.press("role:button[Add worker]")?;
    app.type_text("label:Connect info", "abc234")?;
    app.press("role:button[Add]")?;
    app.wait_for("text:added abc234")?;
    app.wait_for("text:paired · build-01")?;
    Ok(())
}

/// Enter in the paste field adds too, and an error code shows with its glyph.
#[test]
fn enter_adds_and_an_error_shows_its_code() -> Result<(), Box<dyn Error>> {
    let mut app = start()?;
    app.press("role:button[Add worker]")?;
    app.type_text("label:Connect info", "denied")?;
    app.submit("label:Connect info")?;
    app.wait_for("text:added denied")?;
    app.wait_for("text:pair.denied")?;
    Ok(())
}
