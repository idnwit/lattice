use std::fmt;

use lattice_input_events::{InputEvent, InputEventRecord, encode_event};
use lattice_sync_state::{Node, encode_node};
use lattice_view_tree::{Tone, ViewNode, ViewTree, Widget, encode_tree};

use crate::abi::{runner, viewer};
use crate::cell::{STATE_BUSY, with_state};
use crate::runner::RunnerExport;
use crate::viewer::ViewerExport;
use crate::{Action, INVALID_INPUT_EVENT, RenderEnv, Runner, Viewer};

#[derive(Debug, PartialEq, Eq)]
struct Refused;

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("refused")
    }
}

/// Runner keeping a counter in a one-field string node.
#[derive(Default)]
struct Counter {
    count: u32,
}

impl Runner for Counter {
    type Error = Refused;

    fn init(&mut self, params: &[u8]) -> Result<(), Refused> {
        if params.is_empty() {
            Ok(())
        } else {
            Err(Refused)
        }
    }

    fn load(&mut self, state: &[u8]) -> Result<(), Refused> {
        let text = std::str::from_utf8(state).map_err(|_| Refused)?;
        self.count = text.parse().map_err(|_| Refused)?;
        Ok(())
    }

    fn intent(&mut self, method: &str, _payload: &[u8]) -> Result<(), Refused> {
        match method {
            "bump" => {
                self.count += 1;
                Ok(())
            }
            _ => Err(Refused),
        }
    }

    fn state(&self) -> Node {
        Node::string(&self.count.to_string())
    }
}

type CounterExport = RunnerExport<Counter>;

fn env(instance: &str) -> viewer::RenderEnv {
    viewer::RenderEnv {
        instance: instance.to_owned(),
        project: Some("p1".to_owned()),
        focused_instance: None,
        focused_project: None,
    }
}

/// Viewer rendering its loaded text and the rendered instance id.
#[derive(Default)]
struct Echo {
    text: String,
}

impl Echo {
    fn tree(text: &str, instance: &str) -> ViewTree {
        ViewTree {
            vocabulary_version: 0,
            nodes: vec![ViewNode {
                key: "root".to_owned(),
                parent: None,
                widget: Widget::Text {
                    text: format!("{text}@{instance}"),
                    tone: Tone::Default,
                },
            }],
        }
    }
}

impl Viewer for Echo {
    type Error = Refused;

    fn load(&mut self, state: &[u8]) -> Result<(), Refused> {
        self.text = String::from_utf8(state.to_vec()).map_err(|_| Refused)?;
        Ok(())
    }

    fn render(&self, env: &RenderEnv) -> ViewTree {
        Self::tree(&self.text, env.instance())
    }

    fn handle(&self, event: &InputEventRecord) -> Result<Vec<Action>, Refused> {
        match &event.event {
            InputEvent::Press => Ok(vec![
                Action::new("first", event.key.clone().into_bytes()),
                Action::new("second", Vec::new()),
            ]),
            _ => Err(Refused),
        }
    }
}

type EchoExport = ViewerExport<Echo>;

fn press(key: &str) -> Vec<u8> {
    encode_event(&InputEventRecord {
        key: key.to_owned(),
        event: InputEvent::Press,
    })
}

#[test]
fn state_cell_starts_at_default_and_keeps_writes() {
    #[derive(Default)]
    struct Slot(u8);
    assert_eq!(with_state(|slot: &mut Slot| slot.0), Ok(0));
    assert_eq!(with_state(|slot: &mut Slot| slot.0 = 7), Ok(()));
    assert_eq!(with_state(|slot: &mut Slot| slot.0), Ok(7));
}

#[test]
fn state_cell_resets_when_another_type_is_asked_for() {
    #[derive(Default)]
    struct First(u8);
    #[derive(Default)]
    struct Second(u8);
    assert_eq!(with_state(|first: &mut First| first.0 = 3), Ok(()));
    assert_eq!(with_state(|second: &mut Second| second.0), Ok(0));
    assert_eq!(with_state(|first: &mut First| first.0), Ok(0));
}

#[test]
fn state_cell_refuses_reentrant_access_wr_33() {
    #[derive(Default)]
    struct Slot;
    let nested = with_state(|_: &mut Slot| with_state(|_: &mut Slot| ()));
    assert_eq!(nested, Ok(Err(STATE_BUSY)));
}

#[test]
fn runner_glue_returns_app_error_text() {
    use runner::Guest;
    assert_eq!(CounterExport::init(vec![1]), Err("refused".to_owned()));
    assert_eq!(
        CounterExport::intent("nope".to_owned(), Vec::new()),
        Err("refused".to_owned())
    );
}

#[test]
fn runner_glue_encodes_state_node_canonically_wr_31() {
    use runner::Guest;
    assert_eq!(CounterExport::init(Vec::new()), Ok(()));
    assert_eq!(CounterExport::intent("bump".to_owned(), Vec::new()), Ok(()));
    assert_eq!(CounterExport::state(), encode_node(&Node::string("1")));
    assert_eq!(CounterExport::load(b"41".to_vec()), Ok(()));
    assert_eq!(CounterExport::intent("bump".to_owned(), Vec::new()), Ok(()));
    assert_eq!(CounterExport::state(), encode_node(&Node::string("42")));
}

#[test]
fn viewer_glue_renders_with_the_given_env() {
    use viewer::Guest;
    assert_eq!(EchoExport::load(b"hi".to_vec()), Ok(()));
    assert_eq!(
        EchoExport::render(env("i1")),
        encode_tree(&Echo::tree("hi", "i1"))
    );
    assert_eq!(EchoExport::load(vec![0xff]), Err("refused".to_owned()));
    assert_eq!(
        EchoExport::render(env("i2")),
        encode_tree(&Echo::tree("hi", "i2"))
    );
}

#[test]
fn viewer_glue_keeps_action_order_wr_46() {
    use viewer::Guest;
    let actions = EchoExport::handle(press("k")).expect("press is handled");
    let got: Vec<(String, Vec<u8>)> = actions
        .into_iter()
        .map(|action| (action.method, action.payload))
        .collect();
    let want = vec![
        ("first".to_owned(), b"k".to_vec()),
        ("second".to_owned(), Vec::new()),
    ];
    assert_eq!(got, want);
}

#[test]
fn viewer_glue_rejects_invalid_event_bytes_before_the_app() {
    use viewer::Guest;
    let cases: [(&str, Vec<u8>); 3] = [
        ("empty", Vec::new()),
        ("trailing", [press("k"), vec![0]].concat()),
        ("empty-key", press("")),
    ];
    for (name, bytes) in cases {
        let got = EchoExport::handle(bytes).map(|_| ());
        assert_eq!(got, Err(INVALID_INPUT_EVENT.to_owned()), "case={name}");
    }
}

#[test]
fn render_env_exposes_every_wit_field_wa_6() {
    let env = RenderEnv::from(viewer::RenderEnv {
        instance: "i".to_owned(),
        project: Some("p".to_owned()),
        focused_instance: Some("fi".to_owned()),
        focused_project: Some("fp".to_owned()),
    });
    let got = (
        env.instance(),
        env.project(),
        env.focused_instance(),
        env.focused_project(),
    );
    assert_eq!(got, ("i", Some("p"), Some("fi"), Some("fp")));
}

#[test]
fn action_keeps_its_segment_and_payload_wr_8() {
    let action = Action::new("set_note", vec![1, 2]);
    assert_eq!(
        (action.method(), action.payload()),
        ("set_note", &[1_u8, 2][..])
    );
}
