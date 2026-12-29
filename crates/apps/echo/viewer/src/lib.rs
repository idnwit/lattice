#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

use lattice_app_guest::input_events::{InputEvent, InputEventRecord, KeyName};
use lattice_app_guest::view_tree::{Tone, ViewNode, ViewTree, Widget};
use lattice_app_guest::{Action, RenderEnv, Viewer, export_viewer_v1_1};
use lattice_echo_common::{EchoError, EchoState, SEND_METHOD};

const KEY_ROOT: &str = "echo.root";
const KEY_TEXT: &str = "echo.text";
const KEY_INPUT: &str = "echo.input";

/// The echo viewer: shows the output tail and forwards input as `send`.
#[derive(Default)]
struct EchoViewer {
    state: EchoState,
}

/// Last `max` bytes of `text` on a char boundary.
fn tail_chars(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut start = text.len() - max;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

fn node(key: &str, parent: Option<&str>, widget: Widget) -> ViewNode {
    ViewNode {
        key: key.to_owned(),
        parent: parent.map(str::to_owned),
        widget,
    }
}

impl Viewer for EchoViewer {
    type Error = EchoError;

    fn load(&mut self, state: &[u8]) -> Result<(), EchoError> {
        self.state = EchoState::decode(state)?;
        Ok(())
    }

    fn render(&self, _env: &RenderEnv) -> ViewTree {
        let status = if self.state.exited {
            "exited"
        } else {
            "running"
        };
        // `MAX_TEXT_BYTES` of the view tree is 8192; keep the rendered text
        // well under it or every later tree decodes malformed.
        let shown = tail_chars(&self.state.text, 4096);
        let text = format!("{} bytes ({})\n{}", self.state.bytes, status, shown);
        ViewTree {
            vocabulary_version: 0,
            nodes: vec![
                node(KEY_ROOT, None, Widget::Column { gap: 1, grow: true }),
                node(
                    KEY_TEXT,
                    Some(KEY_ROOT),
                    Widget::Text {
                        text,
                        tone: Tone::Default,
                    },
                ),
                node(
                    KEY_INPUT,
                    Some(KEY_ROOT),
                    Widget::Input {
                        placeholder: "type and submit".to_owned(),
                        enabled: true,
                    },
                ),
            ],
        }
    }

    fn handle(&self, event: &InputEventRecord) -> Result<Vec<Action>, EchoError> {
        let payload = match &event.event {
            InputEvent::Submit { text } => text.clone().into_bytes(),
            InputEvent::Key {
                name: KeyName::Character(character),
                shift: false,
                ctrl: false,
                alt: false,
                meta: false,
            } => character.clone().into_bytes(),
            _ => return Ok(Vec::new()),
        };
        Ok(vec![Action::new(SEND_METHOD, payload)])
    }
}

export_viewer_v1_1!(EchoViewer);
