//! Headless semantic tests of the generic vocabulary-v0 interpreter.

use std::error::Error;
use std::rc::Rc;

use lattice_deck_ui::{Delivery, view_tree};
use lattice_view_tree::{Tone, ViewNode, ViewTree, Widget};
use nsh_core::prelude::*;
use nsh_engine::EngineConfig;
use nsh_testing::Headless;

fn node(key: &str, parent: Option<&str>, widget: Widget) -> ViewNode {
    ViewNode {
        key: key.to_owned(),
        parent: parent.map(str::to_owned),
        widget,
    }
}

fn tree(label: &str) -> ViewTree {
    ViewTree {
        vocabulary_version: 0,
        nodes: vec![
            node("root", None, Widget::Column { gap: 1, grow: true }),
            node(
                "title",
                Some("root"),
                Widget::Text {
                    text: "Probe".to_owned(),
                    tone: Tone::Default,
                },
            ),
            node(
                "press",
                Some("root"),
                Widget::Button {
                    label: label.to_owned(),
                    enabled: true,
                },
            ),
            node(
                "disabled",
                Some("root"),
                Widget::Button {
                    label: "Disabled".to_owned(),
                    enabled: false,
                },
            ),
            node(
                "field",
                Some("root"),
                Widget::Input {
                    placeholder: "Submit text".to_owned(),
                    enabled: true,
                },
            ),
        ],
    }
}

#[component]
fn TreeProbe() -> impl IntoElement {
    let events = signal(0_u32);
    let nodes = signal(tree("Increment").nodes);
    let event_nodes = nodes;
    let on_event = Rc::new(move |_| {
        events.update(|count| *count = count.saturating_add(1));
        event_nodes.update(|nodes| {
            if let Some(button) = nodes.iter_mut().find(|node| node.key == "press") {
                button.widget = Widget::Button {
                    label: "Again".to_owned(),
                    enabled: true,
                };
            }
        });
        Delivery::Accepted
    });
    view()
        .child(text(move || format!("events {}", events.get())))
        .child(view_tree(nodes, on_event))
}

/// Probe whose host refuses every event.
#[component]
fn RefusingProbe() -> impl IntoElement {
    let events = signal(0_u32);
    let nodes = signal(tree("Increment").nodes);
    let on_event = Rc::new(move |_| {
        events.update(|count| *count = count.saturating_add(1));
        Delivery::Refused
    });
    view()
        .child(text(move || format!("events {}", events.get())))
        .child(view_tree(nodes, on_event))
}

fn start() -> Result<Headless, Box<dyn Error>> {
    start_probe::<TreeProbe>()
}

fn start_probe<C: Component>() -> Result<Headless, Box<dyn Error>>
where
    C::Props: Default,
{
    let mut config = EngineConfig::new(nsh_testing::windowed_root::<C>());
    config.viewport = nsh_core::Size::new(px(800.0), px(600.0));
    let mut app = Headless::start(config)?;
    app.first_render()?;
    Ok(app)
}

#[test]
fn button_press_and_property_update_are_generic() -> Result<(), Box<dyn Error>> {
    let mut app = start()?;
    app.wait_for("text:Probe")?;
    app.press("role:button[Increment]")?;
    app.wait_for("text:events 1")?;
    app.wait_for("role:button[Again]")?;
    Ok(())
}

#[test]
fn input_submit_is_generic_and_disabled_buttons_do_not_fire() -> Result<(), Box<dyn Error>> {
    let mut app = start()?;
    assert!(app.press("role:button[Disabled]").is_err());
    app.type_text("Submit text", "hello")?;
    app.submit("id:view:field")?;
    app.wait_for("text:events 1")?;
    Ok(())
}

#[test]
fn refused_submit_keeps_the_typed_draft_and_accepted_submit_clears_it() -> Result<(), Box<dyn Error>>
{
    let mut refused = start_probe::<RefusingProbe>()?;
    refused.type_text("Submit text", "hello")?;
    refused.submit("id:view:field")?;
    refused.wait_for("text:events 1")?;
    assert_eq!(
        refused.screen().input_text("id:view:field"),
        Ok(Some("hello"))
    );

    let mut accepted = start()?;
    accepted.type_text("Submit text", "hello")?;
    accepted.submit("id:view:field")?;
    accepted.wait_for("text:events 1")?;
    assert_eq!(accepted.screen().input_text("id:view:field"), Ok(Some("")));
    Ok(())
}
