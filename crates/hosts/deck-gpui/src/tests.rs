//! Window-level tests on the GPUI test platform: clicks and keystrokes on the
//! rendered shell reach the host as `ShellInput`, with `Delivery` semantics.

use std::rc::Rc;
use std::sync::mpsc::{Receiver, sync_channel};

use gpui::{
    AppContext as _, ClipboardItem, Entity, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers,
    TestAppContext, VisualTestContext,
};
use lattice_deck_model::{
    ChromeInput, DeckModel, LinkPath, LinkState, ShellInput, ShellSurface, ViewerInput,
    WorkerConfig,
};
use lattice_input_events::InputEvent;

use crate::fixtures::{Fixture, apply_tree, demo_nodes, demo_with_field, direct, iid, worker};
use crate::render::FIRST_RUN_SCOPE;
use crate::render::add_worker::{CLOSE_SCOPE, COPY_SCOPE, DONE_SCOPE, PASTE_SCOPE, SUBMIT_SCOPE};
use crate::render::chrome::ADD_WORKER_OPEN_SCOPE;
use crate::{DeckView, Delivery, SinkReply};

mod app_picker;
mod cell_shapes;
mod ime;
mod projects;
mod shortcuts;
mod terminal;
mod terminal_overlays;
mod ux;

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

    /// Sends a full key press (down then up), as keyboard activation needs.
    fn press(&mut self, source: &'static str) {
        let keystroke = Keystroke::parse(source).expect("valid test keystroke");
        self.cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        self.cx.simulate_event(KeyUpEvent { keystroke });
    }

    fn focused_scope(&mut self) -> Option<String> {
        let view = self.view.clone();
        self.cx
            .update(move |window, app| view.read(app).focused_scope(window))
    }

    fn tab_to(&mut self, scope: &str) {
        for _ in 0..16 {
            self.cx.simulate_keystrokes("tab");
            if self.focused_scope().as_deref() == Some(scope) {
                return;
            }
        }
        panic!(
            "tab did not reach {scope}; focused={:?}",
            self.focused_scope()
        );
    }

    fn set_link(&mut self, link: LinkState) {
        let worker = worker();
        self.model.update(&mut self.cx, |model, _| {
            model
                .set_link(&worker, link)
                .expect("fixture worker exists");
        });
        self.sync();
    }

    fn drain(&self) -> Vec<ShellInput> {
        self.inputs.try_iter().collect()
    }

    fn a11y_json(&mut self) -> String {
        self.cx.simulate_accessibility_activation();
        self.sync();
        self.cx
            .update(|window, _| window.debug_a11y_tree_json())
            .unwrap_or_default()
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

fn chrome(input: ChromeInput) -> ShellInput {
    ShellInput::Chrome(input)
}

#[test]
fn the_rail_plus_entry_opens_the_paste_dialog() {
    let mut harness = Harness::new(ready());
    assert!(!harness.rendered("chrome:add-worker-field"));
    harness.click("chrome:add-worker-open");
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::OpenAddWorker)],
        "the rail + entry emits exactly OpenAddWorker"
    );
    assert!(
        harness.rendered("chrome:add-worker-field"),
        "the reply frame carries the open dialog"
    );
}

#[test]
fn typing_and_enter_in_the_paste_field_submits_the_payload() {
    let mut harness = Harness::new(ready());
    harness.click("chrome:add-worker-open");
    harness.click("chrome:add-worker-field");
    harness.cx.simulate_input("{\"version\":1}");
    harness.cx.simulate_keystrokes("enter");
    assert_eq!(
        harness.drain().last(),
        Some(&chrome(ChromeInput::SubmitAddWorkerPayload {
            payload: "{\"version\":1}".to_owned()
        }))
    );
}

#[test]
fn the_add_button_submits_the_current_draft() {
    let mut harness = Harness::new(ready());
    harness.click("chrome:add-worker-open");
    harness.click("chrome:add-worker-field");
    harness.cx.simulate_input("payload");
    harness.click("chrome:add-worker-submit");
    assert_eq!(
        harness.drain().last(),
        Some(&chrome(ChromeInput::SubmitAddWorkerPayload {
            payload: "payload".to_owned()
        }))
    );
}

#[test]
fn escape_and_the_close_chip_close_the_dialog() {
    let mut harness = Harness::new(ready());
    harness.click("chrome:add-worker-open");
    harness.cx.simulate_keystrokes("escape");
    assert_eq!(
        harness.drain().last(),
        Some(&chrome(ChromeInput::CloseAddWorker))
    );
    assert!(!harness.rendered("chrome:add-worker-field"));
    harness.click("chrome:add-worker-open");
    harness.click("chrome:add-worker-close");
    assert_eq!(
        harness.drain().last(),
        Some(&chrome(ChromeInput::CloseAddWorker))
    );
    assert!(!harness.rendered("chrome:add-worker-field"));
}

#[test]
fn the_result_surface_copy_and_done_emit_their_chrome_inputs() {
    let mut harness = Harness::new(ready());
    harness.click("chrome:add-worker-open");
    harness.model.update(&mut harness.cx, |model, _| {
        model.report_add_worker_pinned(worker(), "b1", "{\"version\":1,\"deck\":true}");
    });
    harness.sync();
    assert!(harness.rendered("chrome:add-worker-copy"));
    assert!(harness.rendered("chrome:add-worker-done"));
    assert!(harness.rendered("chrome:add-worker-payload"));
    assert!(harness.rendered("chrome:add-worker-result:connected"));
    assert!(!harness.rendered("chrome:add-worker-field"));
    harness.click("chrome:add-worker-copy");
    harness.click("chrome:add-worker-done");
    let inputs = harness.drain();
    assert_eq!(
        inputs[inputs.len() - 2..],
        [
            chrome(ChromeInput::CopyAddWorkerDeckPayload),
            chrome(ChromeInput::CloseAddWorker),
        ]
    );
    assert!(!harness.rendered("chrome:add-worker-copy"));
}

#[test]
fn a_reported_error_keeps_the_dialog_open() {
    let mut harness = Harness::new(ready());
    harness.click("chrome:add-worker-open");
    harness.model.update(&mut harness.cx, |model, _| {
        model.report_add_worker_error("pair.peer_mismatch");
    });
    harness.sync();
    assert!(
        harness.rendered("chrome:add-worker-field"),
        "AW-8: an invalid submission pins nothing and keeps the dialog open"
    );
    assert!(harness.rendered("chrome:add-worker-error"));
    assert!(harness.rendered("chrome:add-worker-error-glyph"));
    assert!(!harness.rendered("chrome:add-worker-pending"));
    assert!(!harness.rendered("chrome:add-worker-pending-glyph"));
}

#[test]
fn the_paste_chord_appends_clipboard_text_to_the_draft() {
    let mut harness = Harness::new(ready());
    harness
        .cx
        .write_to_clipboard(ClipboardItem::new_string("{\"version\":1}\n".to_owned()));
    harness.click("chrome:add-worker-open");
    harness.cx.simulate_keystrokes("ctrl-v");
    harness.cx.simulate_keystrokes("enter");
    assert_eq!(
        harness.drain().last(),
        Some(&chrome(ChromeInput::SubmitAddWorkerPayload {
            payload: "{\"version\":1}\n".to_owned()
        }))
    );
}

#[test]
fn the_overlay_blocks_background_clicks_while_open() {
    let mut harness = Harness::new(ready());
    harness.click("chrome:add-worker-open");
    harness.click("chrome:add-worker-open");
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::OpenAddWorker)],
        "the second click lands on the occluding overlay, not the rail entry"
    );
}

#[test]
fn a_host_error_after_submit_keeps_the_pasted_draft() {
    let mut harness = Harness::new(ready());
    harness.click("chrome:add-worker-open");
    harness.cx.simulate_input("payload");
    harness.cx.simulate_keystrokes("enter");
    harness.model.update(&mut harness.cx, |model, _| {
        model.report_add_worker_error("pair.peer_mismatch");
    });
    harness.sync();
    harness.cx.simulate_keystrokes("enter");
    let inputs = harness.drain();
    assert_eq!(
        inputs[inputs.len() - 2..],
        [
            chrome(ChromeInput::SubmitAddWorkerPayload {
                payload: "payload".to_owned()
            }),
            chrome(ChromeInput::SubmitAddWorkerPayload {
                payload: "payload".to_owned()
            }),
        ]
    );
}

#[test]
fn escape_closes_the_result_surface_without_a_text_field() {
    let mut harness = Harness::new(ready());
    harness.click("chrome:add-worker-open");
    harness.model.update(&mut harness.cx, |model, _| {
        model.report_add_worker_pinned(worker(), "b1", "{}".to_owned());
    });
    harness.sync();
    harness.cx.simulate_keystrokes("escape");
    assert_eq!(
        harness.drain().last(),
        Some(&chrome(ChromeInput::CloseAddWorker))
    );
    assert!(!harness.rendered("chrome:add-worker-copy"));
}

#[test]
fn the_first_run_empty_state_offers_the_same_dialog_entry() {
    let fixture = Fixture {
        model: lattice_deck_model::DeckModel::default(),
    };
    let mut harness = Harness::new(fixture);
    assert!(harness.rendered("chrome:first-run-add-worker"));
    harness.click("chrome:first-run-add-worker");
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::OpenAddWorker)],
        "AW-3: both entries open the identical dialog through one command"
    );
    assert!(harness.rendered("chrome:add-worker-field"));
}

#[test]
fn a_pinned_worker_never_shows_the_first_run_state() {
    let mut harness = Harness::new(ready());
    assert!(
        !harness.rendered("chrome:first-run-add-worker"),
        "AW-4: with one worker pinned the rail + is the only entry"
    );
    assert!(harness.rendered("chrome:add-worker-open"));
}

#[test]
fn pending_dialog_waits_and_refuses_duplicate_submits() {
    let mut harness = Harness::new(ready());
    harness.click("chrome:add-worker-open");
    assert_eq!(harness.drain(), [chrome(ChromeInput::OpenAddWorker)]);
    harness.click("chrome:add-worker-field");
    harness.cx.simulate_input("payload");
    harness.click("chrome:add-worker-submit");
    assert!(harness.rendered("chrome:add-worker-pending"));
    assert!(harness.rendered("chrome:add-worker-pending-glyph"));
    assert!(!harness.rendered("chrome:add-worker-error"));
    assert_eq!(harness.focused_scope().as_deref(), Some(PASTE_SCOPE));
    harness.cx.simulate_keystrokes("enter");
    harness.click("chrome:add-worker-submit");
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::SubmitAddWorkerPayload {
            payload: "payload".to_owned()
        })]
    );
}

#[test]
fn host_error_clears_pending_and_renders_failed_status() {
    let mut harness = Harness::new(ready());
    harness.click("chrome:add-worker-open");
    assert_eq!(harness.drain(), [chrome(ChromeInput::OpenAddWorker)]);
    harness.click("chrome:add-worker-field");
    harness.cx.simulate_input("payload");
    harness.click("chrome:add-worker-submit");
    harness.model.update(&mut harness.cx, |model, _| {
        model.report_add_worker_error("pair.peer_mismatch");
    });
    harness.sync();
    assert!(harness.rendered("chrome:add-worker-field"));
    assert!(harness.rendered("chrome:add-worker-error"));
    assert!(harness.rendered("chrome:add-worker-error-glyph"));
    assert!(!harness.rendered("chrome:add-worker-pending"));
    assert!(!harness.rendered("chrome:add-worker-pending-glyph"));
    harness.cx.simulate_keystrokes("enter");
    let submits: Vec<_> = harness
        .drain()
        .into_iter()
        .filter(|input| {
            matches!(
                input,
                ShellInput::Chrome(ChromeInput::SubmitAddWorkerPayload { .. })
            )
        })
        .collect();
    assert_eq!(
        submits,
        [
            chrome(ChromeInput::SubmitAddWorkerPayload {
                payload: "payload".to_owned()
            }),
            chrome(ChromeInput::SubmitAddWorkerPayload {
                payload: "payload".to_owned()
            }),
        ]
    );
}

#[test]
fn result_status_tracks_live_link_transitions() {
    let mut harness = Harness::new(ready());
    harness.click("chrome:add-worker-open");
    harness.model.update(&mut harness.cx, |model, _| {
        model.report_add_worker_pinned(worker(), "b1", "{\"version\":1,\"deck\":true}");
    });
    harness.sync();
    assert!(harness.rendered("chrome:add-worker-result:connected"));
    harness.set_link(LinkState::Stalled {
        path: LinkPath::Direct,
    });
    assert!(harness.rendered("chrome:add-worker-result:stalled"));
    assert!(!harness.rendered("chrome:add-worker-result:connected"));
    harness.set_link(LinkState::Offline {
        code: "reliable.unreachable",
    });
    assert!(harness.rendered("chrome:add-worker-result:offline"));
    harness.set_link(LinkState::Connecting);
    assert!(harness.rendered("chrome:add-worker-result:connecting"));
}

#[test]
fn closing_restores_the_previously_focused_scope() {
    let mut harness = Harness::new(ready());
    harness.click("chrome:add-worker-open");
    assert_eq!(harness.focused_scope().as_deref(), Some(PASTE_SCOPE));
    harness.cx.simulate_keystrokes("escape");
    assert!(!harness.rendered("chrome:add-worker-field"));
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(ADD_WORKER_OPEN_SCOPE)
    );
}

#[test]
fn modal_tab_cycles_only_dialog_controls() {
    let mut harness = Harness::new(ready());
    harness.click("chrome:add-worker-open");
    assert_eq!(harness.focused_scope().as_deref(), Some(PASTE_SCOPE));
    harness.cx.simulate_keystrokes("tab");
    assert_eq!(harness.focused_scope().as_deref(), Some(SUBMIT_SCOPE));
    harness.cx.simulate_keystrokes("tab");
    assert_eq!(harness.focused_scope().as_deref(), Some(CLOSE_SCOPE));
    harness.cx.simulate_keystrokes("tab");
    assert_eq!(harness.focused_scope().as_deref(), Some(PASTE_SCOPE));
    harness.cx.simulate_keystrokes("shift-tab");
    assert_eq!(harness.focused_scope().as_deref(), Some(CLOSE_SCOPE));
    harness.cx.simulate_keystrokes("shift-tab");
    assert_eq!(harness.focused_scope().as_deref(), Some(SUBMIT_SCOPE));
}

#[test]
fn keyboard_activates_the_dialog_close_chip() {
    let mut harness = Harness::new(ready());
    harness.click("chrome:add-worker-open");
    harness.drain();
    harness.cx.simulate_keystrokes("shift-tab");
    assert_eq!(harness.focused_scope().as_deref(), Some(CLOSE_SCOPE));
    harness.press("enter");
    assert_eq!(harness.drain(), [chrome(ChromeInput::CloseAddWorker)]);
    assert!(!harness.rendered("chrome:add-worker-field"));
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(ADD_WORKER_OPEN_SCOPE)
    );
}

#[test]
fn keyboard_reaches_and_activates_add_worker_controls() {
    let mut harness = Harness::new(ready());
    harness.tab_to(ADD_WORKER_OPEN_SCOPE);
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(ADD_WORKER_OPEN_SCOPE)
    );
    harness.press("enter");
    assert_eq!(harness.drain(), [chrome(ChromeInput::OpenAddWorker)]);
    assert!(harness.rendered("chrome:add-worker-field"));
    assert_eq!(harness.focused_scope().as_deref(), Some(PASTE_SCOPE));
    harness.cx.simulate_input("payload");
    harness.cx.simulate_keystrokes("tab");
    assert_eq!(harness.focused_scope().as_deref(), Some(SUBMIT_SCOPE));
    harness.press("enter");
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::SubmitAddWorkerPayload {
            payload: "payload".to_owned()
        })]
    );
    harness.model.update(&mut harness.cx, |model, _| {
        model.report_add_worker_pinned(worker(), "b1", "{\"version\":1}");
    });
    harness.sync();
    assert_eq!(harness.focused_scope().as_deref(), Some(COPY_SCOPE));
    harness.press("enter");
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::CopyAddWorkerDeckPayload)]
    );
    harness.cx.simulate_keystrokes("tab");
    assert_eq!(harness.focused_scope().as_deref(), Some(DONE_SCOPE));
    harness.press("space");
    assert_eq!(harness.drain(), [chrome(ChromeInput::CloseAddWorker)]);
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(ADD_WORKER_OPEN_SCOPE)
    );
}

#[test]
fn first_run_keyboard_path_opens_dialog_and_restores_focus() {
    let fixture = Fixture {
        model: DeckModel::default(),
    };
    let mut harness = Harness::new(fixture);
    harness.tab_to(ADD_WORKER_OPEN_SCOPE);
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(ADD_WORKER_OPEN_SCOPE)
    );
    harness.tab_to(FIRST_RUN_SCOPE);
    assert_eq!(harness.focused_scope().as_deref(), Some(FIRST_RUN_SCOPE));
    harness.press("enter");
    assert_eq!(harness.drain(), [chrome(ChromeInput::OpenAddWorker)]);
    assert!(harness.rendered("chrome:add-worker-field"));
    assert_eq!(harness.focused_scope().as_deref(), Some(PASTE_SCOPE));
    harness.cx.simulate_keystrokes("escape");
    assert_eq!(harness.focused_scope().as_deref(), Some(FIRST_RUN_SCOPE));
    assert!(!harness.rendered("chrome:add-worker-field"));
}

#[test]
fn closing_result_after_first_run_disappears_falls_back_to_rail() {
    let fixture = Fixture {
        model: DeckModel::default(),
    };
    let mut harness = Harness::new(fixture);
    harness.click("chrome:first-run-add-worker");
    assert_eq!(harness.drain(), [chrome(ChromeInput::OpenAddWorker)]);
    assert_eq!(harness.focused_scope().as_deref(), Some(PASTE_SCOPE));
    harness.model.update(&mut harness.cx, |model, _| {
        model.upsert_worker(WorkerConfig::new(worker(), "b1", direct()));
        model.report_add_worker_pinned(worker(), "b1", "{}".to_owned());
    });
    harness.sync();
    assert!(!harness.rendered("chrome:first-run-add-worker"));
    assert_eq!(harness.focused_scope().as_deref(), Some(COPY_SCOPE));
    harness.click("chrome:add-worker-done");
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(ADD_WORKER_OPEN_SCOPE),
        "missing first-run restore target falls back to the rail + entry"
    );
}

#[test]
fn reopen_while_pending_keeps_waiting_state_and_blocks_submit() {
    let mut harness = Harness::new(ready());
    harness.click("chrome:add-worker-open");
    harness.drain();
    harness.click("chrome:add-worker-field");
    harness.cx.simulate_input("first");
    harness.cx.simulate_keystrokes("enter");
    assert!(harness.rendered("chrome:add-worker-pending"));
    harness.cx.simulate_keystrokes("escape");
    assert!(!harness.rendered("chrome:add-worker-field"));
    harness.drain();
    harness.click("chrome:add-worker-open");
    assert_eq!(harness.drain(), [chrome(ChromeInput::OpenAddWorker)]);
    assert!(harness.rendered("chrome:add-worker-pending"));
    assert!(harness.rendered("chrome:add-worker-pending-glyph"));
    harness.cx.simulate_keystrokes("enter");
    harness.click("chrome:add-worker-submit");
    assert!(harness.drain().is_empty(), "duplicate submit stays refused");
}

#[test]
fn draft_clears_after_successful_pin_and_reopen() {
    let mut harness = Harness::new(ready());
    harness.click("chrome:add-worker-open");
    assert_eq!(harness.drain(), [chrome(ChromeInput::OpenAddWorker)]);
    harness.click("chrome:add-worker-field");
    harness.cx.simulate_input("payload");
    harness.click("chrome:add-worker-submit");
    harness.model.update(&mut harness.cx, |model, _| {
        model.report_add_worker_pinned(worker(), "b1", "{\"version\":1}");
    });
    harness.sync();
    assert!(harness.rendered("chrome:add-worker-payload"));
    harness.click("chrome:add-worker-done");
    harness.drain();
    harness.click("chrome:add-worker-open");
    harness.drain();
    assert_eq!(harness.focused_scope().as_deref(), Some(PASTE_SCOPE));
    harness.press("enter");
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::SubmitAddWorkerPayload {
            payload: String::new()
        })]
    );
}

#[test]
fn alt_enter_is_ignored_in_the_add_worker_paste_field() {
    let mut harness = Harness::new(ready());
    harness.click("chrome:add-worker-open");
    harness.drain();
    harness.click("chrome:add-worker-field");
    harness.cx.simulate_input("payload");
    harness.cx.simulate_keystrokes("alt-enter");
    assert!(harness.drain().is_empty());
    assert!(harness.rendered("chrome:add-worker-field"));
    harness.cx.simulate_keystrokes("enter");
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::SubmitAddWorkerPayload {
            payload: "payload".to_owned()
        })]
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

#[test]
fn title_bar_and_rail_render_global_controls_and_pane_body_focuses() {
    let mut harness = Harness::new(ready());
    assert!(harness.rendered(crate::render::chrome::COMMAND_PALETTE_OPEN_SCOPE));
    assert!(harness.rendered(crate::render::chrome::TITLE_ADD_WORKER_SCOPE));
    assert!(harness.rendered(crate::render::chrome::ALL_WORKERS_SCOPE));
    assert!(harness.rendered(crate::render::chrome::SETTINGS_OPEN_SCOPE));
    harness.drain();

    harness.click("pane-body:placement-0");
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::FocusPlacement {
            placement_id: "placement-0".to_owned()
        })]
    );

    harness.click(crate::render::chrome::TITLE_ADD_WORKER_SCOPE);
    assert_eq!(harness.drain(), [chrome(ChromeInput::OpenAddWorker)]);
}

#[test]
fn shell_chords_toggle_sidebar_and_select_worker() {
    let mut harness = Harness::new(ready());
    assert!(harness.rendered("chrome:projects-open"));
    let toggle_sidebar = if cfg!(target_os = "macos") {
        "cmd-b"
    } else {
        "ctrl-shift-b"
    };
    let select_worker = if cfg!(target_os = "macos") {
        "cmd-1"
    } else {
        "ctrl-shift-1"
    };
    harness.drain();
    harness.press(toggle_sidebar);
    harness.cx.run_until_parked();
    assert!(!harness.rendered("chrome:projects-open"));
    harness.press(toggle_sidebar);
    harness.cx.run_until_parked();
    assert!(harness.rendered("chrome:projects-open"));

    harness.press(select_worker);
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::SelectWorker(worker()))]
    );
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
        cx.update(|cx| {
            crate::fonts::register_fonts(cx.text_system())
                .expect("bundled OpenMono Nerd fonts load");
        });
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
