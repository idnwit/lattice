use lattice_input_events::{InputEvent, InputEventRecord, decode_event};
use lattice_view_tree::{Tone, ViewNode, ViewTree, Widget, encode_tree};

use crate::error::DemoError;
use crate::runner::{METHOD_DECREMENT, METHOD_INCREMENT, METHOD_RESET, METHOD_SET_NOTE};
use crate::state::{DemoState, decode_demo_state};

/// Stable root node key.
pub const KEY_ROOT: &str = "demo.root";
/// Stable counter text key.
pub const KEY_COUNT: &str = "demo.count";
/// Stable note text key.
pub const KEY_NOTE: &str = "demo.note";
/// Stable controls row key.
pub const KEY_CONTROLS: &str = "demo.controls";
/// Stable increment button key.
pub const KEY_INCREMENT: &str = "demo.increment";
/// Stable decrement button key.
pub const KEY_DECREMENT: &str = "demo.decrement";
/// Stable reset button key.
pub const KEY_RESET: &str = "demo.reset";
/// Stable one-line note input key.
pub const KEY_NOTE_INPUT: &str = "demo.note-input";

/// One viewer-emitted demo action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DemoAction {
    method: &'static str,
    payload: Vec<u8>,
}

impl DemoAction {
    fn new(method: &'static str, payload: Vec<u8>) -> Self {
        Self { method, payload }
    }

    /// The final action segment.
    pub const fn method(&self) -> &'static str {
        self.method
    }

    /// The exact canonical payload bytes.
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }
}

/// Pure viewer-side rendering and input translation for the demo app.
pub struct ViewerLogic {
    state: DemoState,
}

impl ViewerLogic {
    /// Creates logic at the DEMO-1 initial state.
    pub const fn new() -> Self {
        Self {
            state: DemoState::initial(),
        }
    }

    /// Loads canonical validated committed state bytes.
    ///
    /// # Errors
    ///
    /// [`DemoError::InvalidState`] when the state is malformed or out of
    /// schema. The previous in-memory state remains unchanged.
    pub fn load(&mut self, bytes: &[u8]) -> Result<(), DemoError> {
        let state = decode_demo_state(bytes)?;
        self.state = state;
        Ok(())
    }

    /// Canonical view-tree bytes using widget vocabulary version 0.
    pub fn render(&self) -> Vec<u8> {
        encode_tree(&self.tree())
    }

    /// Translates one canonical input event into zero or one demo actions.
    ///
    /// Relevant button presses and note submissions produce one action in
    /// list order. Every other valid event is ignored with an empty list.
    ///
    /// # Errors
    ///
    /// [`DemoError::InvalidInputEvent`] when the event bytes are malformed,
    /// non-canonical, or invalid under the input-event contract.
    pub fn handle(&self, bytes: &[u8]) -> Result<Vec<DemoAction>, DemoError> {
        let record = decode_event(bytes).map_err(|_| DemoError::InvalidInputEvent)?;
        Ok(self.handle_record(&record))
    }

    /// Translates one decoded input event into zero or one demo actions.
    ///
    /// Relevant button presses and note submissions produce one action in
    /// list order. Every other event is ignored with an empty list.
    pub fn handle_record(&self, record: &InputEventRecord) -> Vec<DemoAction> {
        let action = match (&record.event, record.key.as_str()) {
            (InputEvent::Press, KEY_INCREMENT) => {
                Some(DemoAction::new(METHOD_INCREMENT, Vec::new()))
            }
            (InputEvent::Press, KEY_DECREMENT) => {
                Some(DemoAction::new(METHOD_DECREMENT, Vec::new()))
            }
            (InputEvent::Press, KEY_RESET) => Some(DemoAction::new(METHOD_RESET, Vec::new())),
            (InputEvent::Submit { text }, KEY_NOTE_INPUT) => Some(DemoAction::new(
                METHOD_SET_NOTE,
                crate::runner::encode_note_payload(text),
            )),
            _ => None,
        };
        action.into_iter().collect()
    }

    /// The view tree for the current state, widget vocabulary version 0.
    pub fn tree(&self) -> ViewTree {
        let root = KEY_ROOT.to_owned();
        let controls = KEY_CONTROLS.to_owned();
        ViewTree {
            vocabulary_version: 0,
            nodes: vec![
                node(KEY_ROOT, None, Widget::Column { gap: 1, grow: true }),
                node(
                    KEY_COUNT,
                    Some(&root),
                    Widget::Text {
                        text: format!("Count: {}", self.state.count()),
                        tone: Tone::Default,
                    },
                ),
                node(
                    KEY_NOTE,
                    Some(&root),
                    Widget::Text {
                        text: format!("Note: {}", self.state.note()),
                        tone: Tone::Muted,
                    },
                ),
                node(
                    KEY_CONTROLS,
                    Some(&root),
                    Widget::Row {
                        gap: 1,
                        grow: false,
                    },
                ),
                button(KEY_INCREMENT, &controls, "+"),
                button(KEY_DECREMENT, &controls, "-"),
                button(KEY_RESET, &controls, "Reset"),
                node(
                    KEY_NOTE_INPUT,
                    Some(&root),
                    Widget::Input {
                        placeholder: "Note".to_owned(),
                        enabled: true,
                    },
                ),
            ],
        }
    }
}

impl Default for ViewerLogic {
    fn default() -> Self {
        Self::new()
    }
}

fn node(key: &str, parent: Option<&str>, widget: Widget) -> ViewNode {
    ViewNode {
        key: key.to_owned(),
        parent: parent.map(str::to_owned),
        widget,
    }
}

fn button(key: &str, parent: &str, label: &str) -> ViewNode {
    node(
        key,
        Some(parent),
        Widget::Button {
            label: label.to_owned(),
            enabled: true,
        },
    )
}
