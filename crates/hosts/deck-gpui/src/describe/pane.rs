//! Pane description of one workspace placement: content state, stale
//! treatment, focus ring, and header (WS-29, WS-32 .. WS-35, WS-42 .. WS-46).

use lattice_deck_model::{PaneStaleness, PlacementContent, PlacementFrame};
use lattice_workspace::InstanceId;

use crate::describe::glyph::{Glyph, failed_glyph, link_glyph};
use crate::describe::notice::NoticeDesc;
use crate::describe::tree::{NodeDesc, describe_tree};

/// Renderable pane.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PaneDesc {
    /// Worker-allocated placement id.
    pub(crate) id: String,
    /// Referenced instance: the target of viewer input.
    pub(crate) instance: InstanceId,
    /// Header row.
    pub(crate) header: HeaderDesc,
    /// Content.
    pub(crate) body: PaneBody,
    /// Content is stale and drawn at `DISABLED_OPACITY` (WS-32, WS-33).
    pub(crate) dimmed: bool,
    /// Pane border treatment.
    pub(crate) border: PaneBorder,
    /// The `focus.pane` ring is drawn (WS-29).
    pub(crate) focused: bool,
    /// Not-delivered notice above the content (FB-9).
    pub(crate) notice: Option<NoticeDesc>,
}

/// Pane header row (components.md › Pane header).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HeaderDesc {
    /// Content-state glyph: the error square of a failed pane.
    pub(crate) state: Option<Glyph>,
    /// App name or content-state title.
    pub(crate) title: String,
    /// Link glyph and label of a stale pane (WS-46).
    pub(crate) link: Option<(Glyph, &'static str)>,
    /// Short instance id.
    pub(crate) instance: String,
}

/// Pane border treatment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaneBorder {
    /// `line/subtle` divider.
    Plain,
    /// 1px `status/wait` border of a stalled link (WS-32).
    Stalled,
}

/// Pane content.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PaneBody {
    /// Interpreted main-surface tree.
    Tree(Vec<NodeDesc>),
    /// Non-interactive platform placeholder.
    Placeholder {
        /// Condition, stated once (FB-21).
        title: &'static str,
        /// Detail line; empty draws none.
        detail: &'static str,
    },
}

/// Interim unavailable-viewer copy (01-workspace TBD on PP-48).
const UNAVAILABLE: &str = "Viewer unavailable";

/// Short instance ids are the first 8 characters.
const SHORT_INSTANCE: usize = 8;

/// Describes one placement.
pub(crate) fn describe_pane(placement: &PlacementFrame) -> PaneDesc {
    let staleness = placement.staleness();
    let link = placement.link();
    PaneDesc {
        id: placement.id().to_owned(),
        instance: placement.instance().clone(),
        header: HeaderDesc {
            state: matches!(placement.content(), PlacementContent::FailedInstance { .. })
                .then(failed_glyph),
            title: title(placement.content()),
            link: (staleness != PaneStaleness::Live)
                .then(|| (link_glyph(link.mark()), link.label())),
            instance: placement
                .instance()
                .as_str()
                .chars()
                .take(SHORT_INSTANCE)
                .collect(),
        },
        body: body(placement.content()),
        dimmed: staleness != PaneStaleness::Live,
        border: match staleness {
            PaneStaleness::Stalled => PaneBorder::Stalled,
            PaneStaleness::Live | PaneStaleness::Offline => PaneBorder::Plain,
        },
        focused: placement.focused(),
        notice: placement
            .notice()
            .map(|notice| NoticeDesc::new(placement.instance(), notice)),
    }
}

/// Header title.
///
/// TBD: the failed label copy is open in 01-workspace.md; interim `<app> failed`.
/// TBD: which header titles do absent, incompatible, and loading panes use?
/// No spec owns them; `missing instance`, `incompatible UI`, and `loading` are
/// interim copy carried over from `lattice-deck-ui`.
fn title(content: &PlacementContent) -> String {
    match content {
        PlacementContent::Ready { app, .. } => app.clone(),
        PlacementContent::FailedInstance { app, .. } => format!("{app} failed"),
        PlacementContent::AbsentInstance => "missing instance".to_owned(),
        PlacementContent::Incompatible { .. } => "incompatible UI".to_owned(),
        PlacementContent::Empty => "loading".to_owned(),
        // PP-48: interim copy per the 01-workspace TBD; no app-specific text.
        PlacementContent::Unavailable { .. } => UNAVAILABLE.to_owned(),
    }
}

/// Pane body.
///
/// TBD: which placeholder copy do loading (XT-13), absent (WS-48), and failed
/// panes without a tree use? No spec owns these titles and detail lines; they
/// are interim copy carried over from `lattice-deck-ui`.
fn body(content: &PlacementContent) -> PaneBody {
    match content {
        PlacementContent::Ready { nodes, .. } => PaneBody::Tree(describe_tree(nodes)),
        PlacementContent::Empty => PaneBody::Placeholder {
            title: "Loading",
            detail: "The viewer has not produced an accepted tree",
        },
        // TBD (01-workspace): PP-48 placeholder copy; the body stays empty.
        PlacementContent::Unavailable { .. } => PaneBody::Placeholder {
            title: UNAVAILABLE,
            detail: "",
        },
        PlacementContent::AbsentInstance => PaneBody::Placeholder {
            title: "Instance unavailable",
            detail: "The placement remains while its directory record is absent",
        },
        // WS-43: the incompatible placeholder of VE-18 stays.
        PlacementContent::FailedInstance {
            incompatible: Some(version),
            ..
        } => incompatible(*version),
        // WS-42: the last accepted tree stays at full content.
        PlacementContent::FailedInstance { nodes, .. } if !nodes.is_empty() => {
            PaneBody::Tree(describe_tree(nodes))
        }
        PlacementContent::FailedInstance { .. } => PaneBody::Placeholder {
            title: "Instance failed",
            detail: "The placement remains so the failure stays visible",
        },
        PlacementContent::Incompatible { vocabulary_version } => incompatible(*vocabulary_version),
    }
}

/// VE-18 placeholder: one non-interactive element.
///
/// TBD: what is the VE-18 placeholder copy? `Unsupported UI version` and its
/// detail lines are interim copy carried over from `lattice-deck-ui`.
fn incompatible(version: u32) -> PaneBody {
    PaneBody::Placeholder {
        title: "Unsupported UI version",
        detail: match version {
            0 => "This viewer uses an unsupported UI vocabulary",
            _ => "This deck supports UI vocabulary 0 and 1",
        },
    }
}

#[cfg(test)]
#[path = "pane_tests.rs"]
mod tests;
