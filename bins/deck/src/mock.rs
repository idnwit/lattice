//! Deterministic mock viewer and host-side input pump.

use lattice_deck_model::{
    DeckInputError, DeckModel, InputRoute, LinkPath, LinkState, ShellInput, WorkerConfig, WorkerId,
};
use lattice_input_events::{InputEvent, InputEventRecord, decode_event};
use lattice_view_tree::{Tone, ViewNode, ViewTree, Widget, encode_tree};
use lattice_workspace::InstanceId;

use crate::fixtures::{directory, instance_id, workspace};

/// Replaceable temporary viewer boundary.
///
/// R4.5 replaces implementations of this trait with a WASM viewer host; R4.6
/// replaces the direct method calls with sync replicas and RPC intent.
pub(crate) trait Viewer {
    /// Renders the current confirmed mock state as one vocabulary-v0 tree.
    fn tree(&self) -> ViewTree;

    /// Applies one canonical decoded viewer input event.
    fn input(&mut self, record: &InputEventRecord);
}

/// Deterministic demo viewer used only by this harness.
pub(crate) struct DemoViewer {
    count: u32,
    submissions: Vec<String>,
}

impl DemoViewer {
    pub(crate) fn new() -> Self {
        Self {
            count: 0,
            submissions: Vec::new(),
        }
    }
}

impl Viewer for DemoViewer {
    fn tree(&self) -> ViewTree {
        let submitted = if self.submissions.is_empty() {
            "nothing submitted".to_owned()
        } else {
            format!("{} submitted", self.submissions.len())
        };
        ViewTree {
            vocabulary_version: 0,
            nodes: vec![
                node("root", None, column(2, true)),
                node("title", Some("root"), text("R4 mock viewer", Tone::Default)),
                node(
                    "count",
                    Some("root"),
                    text(&format!("count {}", self.count), Tone::Muted),
                ),
                node("actions", Some("root"), row(2, false)),
                node("increment", Some("actions"), button("Increment", true)),
                node("disabled", Some("actions"), button("Disabled", false)),
                node("input", Some("root"), input("Submit text", true)),
                node("submission", Some("root"), text(&submitted, Tone::Muted)),
                node("@ext/workerpanel", Some("root"), column(1, false)),
                node(
                    "worker-title",
                    Some("@ext/workerpanel"),
                    text("Mock worker", Tone::Default),
                ),
                node(
                    "worker-count",
                    Some("@ext/workerpanel"),
                    text(&submitted, Tone::Muted),
                ),
                node("@ext/tools", Some("root"), column(1, false)),
                node(
                    "tools-title",
                    Some("@ext/tools"),
                    text("Demo tools", Tone::Default),
                ),
                node(
                    "tool-increment",
                    Some("@ext/tools"),
                    button("Tool increment", true),
                ),
                node("@ext/statusbar", Some("root"), row(1, false)),
                node(
                    "status-count",
                    Some("@ext/statusbar"),
                    text(&format!("count {}", self.count), Tone::Muted),
                ),
            ],
        }
    }

    fn input(&mut self, record: &InputEventRecord) {
        match (record.key.as_str(), &record.event) {
            ("increment" | "tool-increment", InputEvent::Press) => {
                self.count = self.count.saturating_add(1);
            }
            ("input", InputEvent::Submit { text }) => {
                self.submissions.push(text.clone());
            }
            _ => {}
        }
    }
}

/// Host-side composition state with viewer type replacement preserved.
pub(crate) struct MockHost<V: Viewer> {
    model: DeckModel,
    worker: WorkerId,
    instance: InstanceId,
    viewer: V,
}

impl<V: Viewer> MockHost<V> {
    /// Builds the deterministic harness and applies the first tree.
    #[expect(
        clippy::expect_used,
        reason = "the fixtures are compile-time schema-v1 constants and the first render is constructed as a valid v0 tree; a mismatch is a programming error in this harness"
    )]
    pub(crate) fn new(viewer: V) -> Self {
        let worker =
            WorkerId::new("mock-worker").expect("literal worker id is bounded and non-empty");
        let instance = instance_id();
        let mut model = DeckModel::default();
        model.upsert_worker(WorkerConfig::new(
            worker.clone(),
            "mock-worker",
            // The in-process mock has no transport, so no RTT is measured.
            LinkState::Connected {
                path: LinkPath::Direct,
                rtt_ms: 0,
            },
        ));
        model
            .ingest_workspace(&worker, &workspace())
            .expect("fixture workspace satisfies workspace schema v1");
        model
            .ingest_directory(&worker, &directory())
            .expect("fixture directory satisfies instance-directory schema v1");
        let mut host = Self {
            model,
            worker,
            instance,
            viewer,
        };
        host.render_viewer();
        host
    }

    /// Current shell frame.
    pub(crate) fn frame(&self) -> lattice_deck_model::ShellFrame {
        self.model.shell_frame()
    }

    /// Routes shell input, feeds canonical bytes to the viewer, and renders confirmation.
    ///
    /// A refusal is returned to the caller and is also recorded by the model as
    /// a not-delivered notice, so it is never silent.
    pub(crate) fn input(&mut self, input: ShellInput) -> Result<(), DeckInputError> {
        if let InputRoute::Viewer { bytes, .. } = self.model.route_input(input)? {
            let record = decode_event(&bytes).map_err(DeckInputError::InvalidEvent)?;
            self.viewer.input(&record);
            self.render_viewer();
        }
        Ok(())
    }

    fn render_viewer(&mut self) {
        let bytes = encode_tree(&self.viewer.tree());
        // The mock constructs trees through the same public contract. If this
        // ever fails, leaving the prior accepted frame visible is the specified
        // malformed-tree behavior and safer than terminating the shell.
        let _ignored = self
            .model
            .apply_view_tree(&self.worker, &self.instance, &bytes);
    }
}

fn column(gap: u32, grow: bool) -> Widget {
    Widget::Column { gap, grow }
}

fn row(gap: u32, grow: bool) -> Widget {
    Widget::Row { gap, grow }
}

fn text(value: &str, tone: Tone) -> Widget {
    Widget::Text {
        text: value.to_owned(),
        tone,
    }
}

fn button(label: &str, enabled: bool) -> Widget {
    Widget::Button {
        label: label.to_owned(),
        enabled,
    }
}

fn input(placeholder: &str, enabled: bool) -> Widget {
    Widget::Input {
        placeholder: placeholder.to_owned(),
        enabled,
    }
}

fn node(key: &str, parent: Option<&str>, widget: Widget) -> ViewNode {
    ViewNode {
        key: key.to_owned(),
        parent: parent.map(str::to_owned),
        widget,
    }
}

#[cfg(test)]
mod tests {
    use lattice_deck_model::{ShellSurface, ViewerInput};
    use lattice_input_events::InputEvent;

    use super::*;

    #[test]
    fn press_flows_as_canonical_bytes_and_updates_confirmed_mock_state() {
        let mut host = MockHost::new(DemoViewer::new());
        let delivered = host.input(ShellInput::Viewer(ViewerInput::new(
            instance_id(),
            ShellSurface::Main,
            "increment",
            InputEvent::Press,
        )));
        assert_eq!(delivered, Ok(()));
        let frame = host.frame();
        let placement = &frame.workspace().sessions()[0].tabs()[0].placements()[0];
        let lattice_deck_model::PlacementContent::Ready { nodes, .. } = placement.content() else {
            panic!("placement remains ready")
        };
        assert!(
            nodes
                .iter()
                .any(|node| matches!(&node.widget, Widget::Text { text, .. } if text == "count 1"))
        );
    }

    #[test]
    fn disabled_mock_input_is_rejected_before_the_viewer() {
        let mut host = MockHost::new(DemoViewer::new());
        let refused = host.input(ShellInput::Viewer(ViewerInput::new(
            instance_id(),
            ShellSurface::Main,
            "disabled",
            InputEvent::Press,
        )));
        assert_eq!(refused, Err(DeckInputError::Disabled));
        assert_eq!(host.viewer.count, 0);
        let frame = host.frame();
        let placement = &frame.workspace().sessions()[0].tabs()[0].placements()[0];
        assert!(
            placement.notice().is_some(),
            "a refusal is visible, never silent"
        );
    }

    #[test]
    fn refused_submit_is_reported_to_the_caller_so_the_draft_survives() {
        let mut host = MockHost::new(DemoViewer::new());
        let refused = host.input(ShellInput::Viewer(ViewerInput::new(
            instance_id(),
            ShellSurface::Main,
            "absent-input",
            InputEvent::Submit {
                text: "keep me".to_owned(),
            },
        )));
        assert_eq!(refused, Err(DeckInputError::AbsentTarget));
        assert!(host.viewer.submissions.is_empty());
    }
}
