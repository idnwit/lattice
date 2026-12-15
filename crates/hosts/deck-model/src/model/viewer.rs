//! Per-instance reconciliation baseline.

use lattice_view_tree::{DiffPlan, ViewTree, diff_trees};

use crate::error::DeckModelError;

#[derive(Clone, Debug, Default)]
pub(super) struct ViewerModel {
    pub(super) baseline: Option<ViewTree>,
    pub(super) incompatible: Option<u32>,
    /// This deck has no usable viewer for the instance (PP-48, WR-49).
    pub(super) unavailable: bool,
    /// The last tree attempt was malformed or incompatible; IE-48 blocks
    /// input until an accepted tree clears it.
    pub(super) input_blocked: bool,
}

impl ViewerModel {
    /// Reconciles `tree` against the baseline and only then replaces it.
    ///
    /// A failed diff leaves the baseline and incompatibility marker untouched.
    pub(super) fn accept(&mut self, tree: ViewTree) -> Result<DiffPlan, DeckModelError> {
        let diff =
            diff_trees(self.baseline.as_ref(), &tree).map_err(DeckModelError::ReconcileFailed)?;
        self.incompatible = None;
        self.unavailable = false;
        self.input_blocked = false;
        self.baseline = Some(tree);
        Ok(diff)
    }
}

#[cfg(test)]
mod tests {
    use lattice_view_tree::{Tone, ViewNode, Widget};

    use super::*;

    fn text_node(key: &str, parent: Option<&str>) -> ViewNode {
        ViewNode {
            key: key.to_owned(),
            parent: parent.map(str::to_owned),
            widget: Widget::Text {
                text: key.to_owned(),
                tone: Tone::Default,
            },
        }
    }

    fn root_tree() -> ViewTree {
        ViewTree {
            vocabulary_version: 0,
            nodes: vec![
                ViewNode {
                    key: "root".to_owned(),
                    parent: None,
                    widget: Widget::Column { gap: 0, grow: true },
                },
                text_node("leaf", Some("root")),
            ],
        }
    }

    #[test]
    fn failed_diff_keeps_the_baseline_and_incompatibility_marker() {
        // Two roots: structurally invalid, so the diff must fail.
        let invalid = ViewTree {
            vocabulary_version: 0,
            nodes: vec![text_node("a", None), text_node("b", None)],
        };
        let mut viewer = ViewerModel {
            baseline: Some(invalid.clone()),
            incompatible: Some(7),
            unavailable: false,
            input_blocked: true,
        };
        let result = viewer.accept(root_tree());
        assert!(matches!(result, Err(DeckModelError::ReconcileFailed(_))));
        assert_eq!(viewer.baseline, Some(invalid));
        assert_eq!(viewer.incompatible, Some(7));
        assert!(viewer.input_blocked);
    }

    #[test]
    fn successful_diff_replaces_the_baseline_and_clears_incompatibility() {
        let mut viewer = ViewerModel {
            baseline: None,
            incompatible: Some(7),
            unavailable: false,
            input_blocked: true,
        };
        let diff = viewer.accept(root_tree()).expect("valid tree reconciles");
        assert!(!diff.ops.is_empty());
        assert_eq!(viewer.baseline, Some(root_tree()));
        assert_eq!(viewer.incompatible, None);
        assert!(!viewer.input_blocked);
    }
}
