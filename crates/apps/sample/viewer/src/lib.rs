#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

use std::fmt;

use lattice_app_guest::input_events::{InputEvent, InputEventRecord};
use lattice_app_guest::sync_state::{Node, Registry, decode_node};
use lattice_app_guest::view_tree::{Tone, ViewNode, ViewTree, Widget};
use lattice_app_guest::{Action, RenderEnv, Viewer, export_viewer};

const KEY_ROOT: &str = "sample.root";
const KEY_COUNT: &str = "sample.count";
const KEY_BUMP: &str = "sample.bump";

/// The committed state is not the sample runner's map.
#[derive(Debug)]
struct InvalidState;

impl fmt::Display for InvalidState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid sample state")
    }
}

/// The last loaded state: the bump count and whether `render` traps.
#[derive(Default)]
struct SampleViewer {
    count: f64,
    trap: bool,
}

fn node(key: &str, parent: Option<&str>, widget: Widget) -> ViewNode {
    ViewNode {
        key: key.to_owned(),
        parent: parent.map(str::to_owned),
        widget,
    }
}

impl Viewer for SampleViewer {
    type Error = InvalidState;

    fn load(&mut self, state: &[u8]) -> Result<(), InvalidState> {
        let Ok(Node::Map(entries)) = decode_node(state, &Registry::new()) else {
            return Err(InvalidState);
        };
        let (Some(Node::Number(count)), Some(Node::String(armed))) =
            (entries.get("count"), entries.get("armed"))
        else {
            return Err(InvalidState);
        };
        self.count = count.get();
        self.trap = armed == "viewer";
        Ok(())
    }

    #[expect(
        clippy::panic,
        reason = "the armed viewer trap is what this fixture tests"
    )]
    fn render(&self, _env: &RenderEnv) -> ViewTree {
        if self.trap {
            panic!("sample viewer render trap");
        }
        let column = Widget::Column { gap: 1, grow: true };
        let count = Widget::Text {
            text: format!("Count: {}", self.count),
            tone: Tone::Default,
        };
        let bump = Widget::Button {
            label: "Bump".to_owned(),
            enabled: true,
        };
        ViewTree {
            vocabulary_version: 0,
            nodes: vec![
                node(KEY_ROOT, None, column),
                node(KEY_COUNT, Some(KEY_ROOT), count),
                node(KEY_BUMP, Some(KEY_ROOT), bump),
            ],
        }
    }

    fn handle(&self, event: &InputEventRecord) -> Result<Vec<Action>, InvalidState> {
        let pressed = matches!(event.event, InputEvent::Press) && event.key == KEY_BUMP;
        Ok(pressed
            .then(|| Action::new("bump", Vec::new()))
            .into_iter()
            .collect())
    }
}

export_viewer!(SampleViewer);
