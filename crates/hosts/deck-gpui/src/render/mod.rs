//! Thin GPUI rendering over the `describe` mapping layer.

mod chrome;
mod pane;
mod style;
mod tree;

use gpui::{Context, Div, ParentElement, Styled, Window, div, px};
use lattice_deck_model::{ShellFrame, ShellSurface, WorkspaceFrame};

use crate::describe::pane::describe_pane;
use crate::tokens::{color, row, space};
use crate::view::{DeckView, Inputs};
use chrome::{panel, rail, status_bar, title_bar};
use pane::{empty_state, pane};
use style::{HAIRLINE, body, hrow, meta};

// TBD: panel widths are not defined in docs/specs/ui or tokens.json. Which
// widths do the worker and tools panels use? Until the spec answers, these
// measurements stay local and are not tokens.
/// Worker panel width in points.
const WORKER_PANEL_WIDTH: f32 = 224.0;
/// Tools panel width in points.
const TOOLS_PANEL_WIDTH: f32 = 280.0;

/// Render pass state: input drafts plus the GPUI window and view context.
pub(crate) struct Ui<'a, 'c> {
    /// Drafts and focus handles.
    pub(crate) inputs: &'a mut Inputs,
    /// Window, for focus queries.
    pub(crate) window: &'a Window,
    /// View context, for listeners and focus handles.
    pub(crate) cx: &'a Context<'c, DeckView>,
}

/// The whole desktop frame of `docs/specs/ui/00-frame.md`.
pub(crate) fn shell(frame: &ShellFrame, ui: &mut Ui) -> Div {
    let tools = frame.tools_panel();
    // TBD: which section labels do the worker and tools panels use? `Worker`
    // and `Tools` are interim; 00-frame.md names the regions only.
    let middle = div()
        .flex()
        .flex_row()
        .flex_1()
        .min_h(px(0.0))
        .child(rail(frame.workers(), ui))
        .child(panel(
            "Worker",
            WORKER_PANEL_WIDTH,
            frame.worker_panel(),
            ShellSurface::WorkerPanel,
            ui,
        ))
        .child(workspace(frame.workspace(), ui));
    // The tools panel is hidden when empty (00-frame.md, Tools panel).
    let middle = if tools.is_empty() {
        middle
    } else {
        middle.child(panel(
            "Tools",
            TOOLS_PANEL_WIDTH,
            tools,
            ShellSurface::Tools,
            ui,
        ))
    };
    div()
        .flex()
        .flex_col()
        .size_full()
        .bg(color::BG_0)
        .child(title_bar(frame.title_bar()))
        .child(middle)
        .child(status_bar(frame.title_bar(), frame.status_bar(), ui))
}

/// Sessions, each tab with its header row and flat placements.
fn workspace(workspace: &WorkspaceFrame, ui: &mut Ui) -> Div {
    let region = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0));
    if workspace.sessions().is_empty() {
        // TBD: what is the FB-20 empty-state copy of the workspace? `No
        // workspace` and its detail are interim copy from `lattice-deck-ui`.
        return region.child(empty_state(
            "No workspace",
            "Placements appear here when the worker publishes them",
        ));
    }
    let mut tabs = Vec::new();
    for tab in workspace
        .sessions()
        .iter()
        .flat_map(|session| session.tabs())
    {
        let tab_row = hrow(space::SP_2)
            .flex_none()
            .h(px(row::ROW_SM))
            .px(px(space::SP_3))
            .bg(color::BG_1)
            .border_b(px(HAIRLINE))
            .border_color(color::LINE)
            .child(body(tab.title().to_owned(), color::FG))
            .child(meta(tab.id().to_owned()));
        let mut panes = div().flex().flex_row().flex_1().min_h(px(0.0));
        for placement in tab.placements() {
            panes = panes.child(pane(&describe_pane(placement), ui));
        }
        tabs.push(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .child(tab_row)
                .child(panes),
        );
    }
    region.children(tabs)
}
