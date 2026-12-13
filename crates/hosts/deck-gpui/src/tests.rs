//! Window-level tests on the GPUI test platform: clicks and keystrokes on the
//! rendered shell reach the host as `ShellInput`, with `Delivery` semantics.

use std::rc::Rc;
use std::sync::mpsc::{Receiver, sync_channel};

use gpui::{AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext};
use lattice_deck_model::{ChromeInput, DeckModel, ShellInput, ShellSurface, ViewerInput};
use lattice_input_events::InputEvent;

use crate::fixtures::{Fixture, apply_tree, demo_nodes, demo_with_field, iid, worker};
use crate::{DeckView, Delivery, SinkReply};

/// Inputs a test can buffer before draining.
const SINK_CAPACITY: usize = 64;

/// A window over a live `DeckModel`: the sink routes each input through the
/// model, records it, and answers with the model's verdict and next frame.
struct Harness {
    cx: VisualTestContext,
    view: Entity<DeckView>,
    model: Entity<DeckModel>,
    inputs: Receiver<ShellInput>,
}

impl Harness {
    fn new(fixture: Fixture) -> Self {
        let mut app = TestAppContext::single();
        let frame = fixture.frame();
        let model = app.new(|_| fixture.model);
        let (sender, inputs) = sync_channel(SINK_CAPACITY);
        let route = model.clone();
        let sink = Rc::new(move |input: ShellInput, cx: &mut gpui::App| {
            sender.try_send(input.clone()).expect("test sink has room");
            route.update(cx, |model, _| {
                let delivery = match model.route_input(input) {
                    Ok(_) => Delivery::Accepted,
                    Err(_) => Delivery::Refused,
                };
                SinkReply {
                    delivery,
                    frame: Some(model.shell_frame()),
                }
            })
        });
        let window = app.add_window(|_, _| DeckView::new(frame, sink));
        let view = window.entity(&app).expect("window root is a DeckView");
        let cx = VisualTestContext::from_window(window.into(), &app);
        cx.run_until_parked();
        Self {
            cx,
            view,
            model,
            inputs,
        }
    }

    /// Pushes the model's current frame into the view, as a host does for a
    /// frame that arrives outside input handling.
    fn sync(&mut self) {
        let model = self.model.clone();
        self.view.update(&mut self.cx, |view, cx| {
            let frame = model.read(cx).shell_frame();
            view.set_frame(frame, cx);
        });
        self.cx.run_until_parked();
    }

    /// Applies `nodes` to instance slot 0 in the model and shows the new frame.
    fn retree(&mut self, nodes: Vec<lattice_view_tree::ViewNode>) {
        self.model
            .update(&mut self.cx, |model, _| apply_tree(model, 0, nodes));
        self.sync();
    }

    fn click(&mut self, selector: &'static str) {
        let bounds = self
            .cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is rendered"));
        self.cx.simulate_click(bounds.center(), Modifiers::none());
        self.cx.run_until_parked();
    }

    fn rendered(&mut self, selector: &'static str) -> bool {
        self.cx.debug_bounds(selector).is_some()
    }

    fn drain(&self) -> Vec<ShellInput> {
        self.inputs.try_iter().collect()
    }
}

fn ready() -> Fixture {
    let mut fixture = Fixture::new(&[(0, Some("running"))]);
    fixture.tree(0, demo_nodes());
    fixture
}

fn viewer(surface: ShellSurface, key: &str, event: InputEvent) -> ShellInput {
    ShellInput::Viewer(ViewerInput::new(iid(0), surface, key, event))
}

fn submit(text: &str) -> ShellInput {
    viewer(
        ShellSurface::Main,
        "field",
        InputEvent::Submit {
            text: text.to_owned(),
        },
    )
}

#[test]
fn an_enabled_button_press_reaches_the_host_and_a_disabled_one_does_not() {
    let mut harness = Harness::new(ready());
    harness.click("main:increment");
    harness.click("main:disabled");
    assert_eq!(
        harness.drain(),
        [viewer(ShellSurface::Main, "increment", InputEvent::Press)]
    );
}

#[test]
fn extension_fragments_emit_on_their_own_surface() {
    let mut harness = Harness::new(ready());
    harness.click("tools:tool-press");
    assert_eq!(
        harness.drain(),
        [viewer(ShellSurface::Tools, "tool-press", InputEvent::Press)]
    );
}

#[test]
fn an_accepted_submit_clears_the_draft() {
    let mut harness = Harness::new(ready());
    harness.click("main:field");
    harness.cx.simulate_input("hi");
    harness.cx.simulate_keystrokes("enter");
    harness.cx.simulate_keystrokes("enter");
    assert_eq!(harness.drain(), [submit("hi"), submit("")]);
}

#[test]
fn toggling_enabled_keeps_the_draft_in_place() {
    let mut harness = Harness::new(ready());
    harness.click("main:field");
    harness.cx.simulate_input("hello");
    harness.retree(demo_with_field(false));
    harness.retree(demo_with_field(true));
    harness.click("main:field");
    harness.cx.simulate_keystrokes("enter");
    assert_eq!(harness.drain(), [submit("hello")]);
}

#[test]
fn the_frame_returned_by_the_sink_is_shown_after_routing() {
    let mut fixture = ready();
    fixture.link(lattice_deck_model::LinkState::Offline { code: "x" });
    let mut harness = Harness::new(fixture);
    assert!(!harness.rendered("dismiss:main:0123456789abcdef0123456789abcdef"));
    harness.click("main:increment");
    assert!(
        harness.rendered("dismiss:main:0123456789abcdef0123456789abcdef"),
        "the refusal notice comes back in the reply frame, with no set_frame call"
    );
}

#[test]
fn a_deferred_set_frame_shows_an_asynchronous_frame() {
    let mut fixture = ready();
    fixture.link(lattice_deck_model::LinkState::Offline { code: "x" });
    let mut harness = Harness::new(fixture);
    harness.model.update(&mut harness.cx, |model, _| {
        // A refused press records the notice the deferred frame carries.
        let _refused =
            model.route_input(viewer(ShellSurface::Main, "increment", InputEvent::Press));
    });
    let (view, model) = (harness.view.clone(), harness.model.clone());
    harness.cx.update(|_, app| {
        app.defer(move |app| {
            let frame = model.read(app).shell_frame();
            view.update(app, |view, cx| view.set_frame(frame, cx));
        });
    });
    harness.cx.run_until_parked();
    assert!(harness.rendered("dismiss:main:0123456789abcdef0123456789abcdef"));
}

#[test]
fn a_refused_submit_keeps_the_draft_and_shows_the_notice() {
    let mut fixture = ready();
    fixture.link(lattice_deck_model::LinkState::Offline { code: "x" });
    let mut harness = Harness::new(fixture);
    harness.click("main:field");
    harness.cx.simulate_input("hi");
    harness.cx.simulate_keystrokes("enter");
    harness.sync();
    harness.cx.simulate_keystrokes("enter");
    assert_eq!(harness.drain(), [submit("hi"), submit("hi")]);
    assert!(harness.rendered("dismiss:main:0123456789abcdef0123456789abcdef"));
}

#[test]
fn dismiss_clears_the_notice_through_the_model() {
    let mut fixture = ready();
    fixture.link(lattice_deck_model::LinkState::Offline { code: "x" });
    let mut harness = Harness::new(fixture);
    harness.click("main:increment");
    harness.sync();
    harness.click("dismiss:main:0123456789abcdef0123456789abcdef");
    harness.sync();
    let inputs = harness.drain();
    assert_eq!(
        inputs.last(),
        Some(&ShellInput::Chrome(ChromeInput::DismissNotice {
            instance: iid(0)
        }))
    );
    assert!(!harness.rendered("dismiss:main:0123456789abcdef0123456789abcdef"));
}

#[test]
fn chrome_clicks_select_workers_and_focus_placements() {
    let mut harness = Harness::new(ready());
    harness.click("worker:b1");
    harness.click("header:placement-0");
    assert_eq!(
        harness.drain(),
        [
            ShellInput::Chrome(ChromeInput::SelectWorker(worker())),
            ShellInput::Chrome(ChromeInput::FocusPlacement {
                placement_id: "placement-0".to_owned()
            }),
        ]
    );
}

#[test]
fn the_tools_panel_is_hidden_when_no_fragment_is_eligible() {
    let mut fixture = Fixture::new(&[(0, Some("running"))]);
    let nodes = demo_nodes()
        .into_iter()
        .filter(|node| node.key != "@ext/tools" && node.key != "tool-press")
        .collect();
    fixture.tree(0, nodes);
    let mut harness = Harness::new(fixture);
    assert!(harness.rendered("main:increment"));
    assert!(!harness.rendered("tools:tool-press"));
}

/// Fixture shown by the headless capture: a focused ready pane with a
/// notice, a failed pane keeping its tree, and a missing instance.
fn capture_fixture(link: lattice_deck_model::LinkState) -> Fixture {
    let mut fixture = Fixture::new(&[(0, Some("running")), (1, Some("failed")), (2, None)]);
    fixture.tree(0, demo_nodes()).tree(1, demo_nodes());
    fixture
        .model
        .route_input(ShellInput::Chrome(ChromeInput::FocusPlacement {
            placement_id: "placement-0".to_owned(),
        }))
        .expect("placement exists");
    fixture.link(lattice_deck_model::LinkState::Offline { code: "x" });
    let _refused =
        fixture
            .model
            .route_input(viewer(ShellSurface::Main, "increment", InputEvent::Press));
    fixture.link(link);
    fixture
}

/// Renders the shell offscreen through the `wgpu` headless renderer and
/// writes `live.png` and `stalled.png` into `$LATTICE_DECK_CAPTURE`.
#[test]
#[ignore = "needs a Vulkan driver; run with LATTICE_DECK_CAPTURE=<dir> -- --ignored"]
fn headless_capture() {
    use gpui::{HeadlessAppContext, px, size};
    use lattice_deck_model::{LinkPath, LinkState};

    let dir = std::path::PathBuf::from(
        std::env::var_os("LATTICE_DECK_CAPTURE").expect("LATTICE_DECK_CAPTURE names a directory"),
    );
    std::fs::create_dir_all(&dir).expect("capture directory is writable");
    let relay = LinkPath::Relay {
        host: "relay.example".to_owned(),
    };
    let cases = [
        (
            "live.png",
            LinkState::Connected {
                path: relay.clone(),
                rtt_ms: 42,
            },
        ),
        ("stalled.png", LinkState::Stalled { path: relay }),
    ];
    for (name, link) in cases {
        let frame = capture_fixture(link).frame();
        let text = std::sync::Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("sans-serif"));
        let mut cx = HeadlessAppContext::with_platform(
            text,
            std::sync::Arc::new(()),
            gpui_platform::current_headless_renderer,
        );
        let sink: crate::InputSink = Rc::new(|_, _| SinkReply {
            delivery: Delivery::Accepted,
            frame: None,
        });
        let window = cx
            .open_window(size(px(1280.0), px(800.0)), |_, cx| {
                cx.new(|_| DeckView::new(frame, sink))
            })
            .expect("headless window opens");
        cx.run_until_parked();
        let image = cx
            .capture_screenshot(window.into())
            .expect("a headless renderer is available");
        image.save(dir.join(name)).expect("png is writable");
    }
}
