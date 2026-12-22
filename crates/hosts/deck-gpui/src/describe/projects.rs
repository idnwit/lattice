//! Project and session tree descriptions of `docs/specs/ui/07-projects.md`.

use lattice_deck_model::{
    LinkMark, PlacementContent, ProjectTree, ProjectTreeRow, SessionCreateFrame, SessionFrame,
    WorkspaceFrame,
};
use lattice_view_tree::{ViewNode, Widget};

use crate::describe::add_worker::DialogStatus;
use crate::describe::glyph::{Glyph, GlyphShape, failed_glyph, link_glyph, waiting_glyph};
use crate::tokens::state;

/// Interim PS-7 empty-state title.
///
/// TBD: what is the empty-tree copy? `No projects yet` is interim.
pub(crate) const EMPTY_TITLE: &str = "No projects yet";

/// Interim PS-7 empty-state detail.
///
/// TBD: what is the empty-tree copy? This detail is interim.
pub(crate) const EMPTY_DETAIL: &str = "Add a project to hold sessions";

/// Label of the per-project session creation entry (PS-13).
pub(crate) const ADD_SESSION_LABEL: &str = "+ Session";

/// Interim waiting copy of a session create row.
///
/// TBD: exact inline waiting copy is open in 07-projects.md.
pub(crate) const SESSION_CREATING_COPY: &str = "creating session…";

/// One session row nested under its project (PS-3, PS-5, PS-50).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ProjectSessionDesc {
    /// Session id, for selectors.
    pub(crate) id: String,
    /// Session title.
    pub(crate) title: String,
    /// Whether this session is selected for its worker (PS-50, PS-58).
    pub(crate) selected: bool,
    /// Leading state glyph derived from the session's active placements, if known.
    pub(crate) state_glyph: Option<Glyph>,
    /// Number of tabs in the session, if known.
    pub(crate) tab_count: Option<usize>,
    /// Whether any active placement in the session renders a terminal.
    pub(crate) is_terminal: bool,
    /// First known application id in the session, if any.
    pub(crate) active_app: Option<String>,
}

/// One project row of the tree (PS-2, PS-4, PS-19).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ProjectRowDesc {
    /// Project id, for selectors.
    pub(crate) id: String,
    /// Display name; synthetic rows use their opaque id (PS-19).
    pub(crate) name: String,
    /// Canonical folder; `None` for synthetic rows.
    pub(crate) folder: Option<String>,
    /// Whether this is the synthetic row of an absent project record.
    pub(crate) synthetic: bool,
    /// Sessions nested beneath the row in workspace order.
    pub(crate) sessions: Vec<ProjectSessionDesc>,
    /// Device-local session-create state of this project (PS-41..PS-49).
    pub(crate) session_create: SessionCreateFrame,
}

/// What the worker panel's project section shows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ProjectsBody {
    /// `/projects` is not confirmed yet, so no tree or empty state is shown.
    Hidden,
    /// The confirmed `/projects` replica is empty (PS-7).
    Empty,
    /// Confirmed project rows in tree order.
    Rows(Vec<ProjectRowDesc>),
}

/// Describes the active worker's tree section.
///
/// PS-7's empty state appears only after confirmation, so a not-yet-confirmed
/// replica never flashes it. `selected_session` marks the selected row and
/// `session_create_state` supplies each known project's device-local state.
pub(crate) fn describe_projects(
    tree: &ProjectTree,
    confirmed: bool,
    selected_session: Option<&str>,
    workspace: &WorkspaceFrame,
    session_create_state: impl Fn(&str) -> SessionCreateFrame,
) -> ProjectsBody {
    if !confirmed {
        return ProjectsBody::Hidden;
    }
    if tree.is_empty() {
        return ProjectsBody::Empty;
    }
    ProjectsBody::Rows(
        tree.rows()
            .iter()
            .map(|row| describe_row(row, selected_session, workspace, &session_create_state))
            .collect(),
    )
}

fn describe_row(
    row: &ProjectTreeRow,
    selected_session: Option<&str>,
    workspace: &WorkspaceFrame,
    session_create_state: &impl Fn(&str) -> SessionCreateFrame,
) -> ProjectRowDesc {
    let sessions = row
        .sessions()
        .iter()
        .map(|session| {
            let frame = workspace
                .sessions()
                .iter()
                .find(|entry| entry.id() == session.id());
            let (is_terminal, active_app) = frame.map(session_app_info).unwrap_or((false, None));
            ProjectSessionDesc {
                id: session.id().to_owned(),
                title: session.title().to_owned(),
                selected: selected_session == Some(session.id()),
                state_glyph: frame.map(session_state_glyph),
                tab_count: frame.map(|entry| entry.tabs().len()),
                is_terminal,
                active_app,
            }
        })
        .collect();
    match row {
        ProjectTreeRow::Known(known) => ProjectRowDesc {
            id: known.id().to_owned(),
            name: known.name().to_owned(),
            folder: Some(known.folder().to_owned()),
            synthetic: false,
            sessions,
            session_create: session_create_state(known.id()),
        },
        // TBD: what label does a synthetic project row show (PS-19)? The
        // opaque project id is interim copy.
        ProjectTreeRow::Unknown(unknown) => ProjectRowDesc {
            id: unknown.id().to_owned(),
            name: unknown.id().to_owned(),
            folder: None,
            synthetic: true,
            sessions,
            session_create: SessionCreateFrame::default(),
        },
    }
}

fn session_app_info(session: &SessionFrame) -> (bool, Option<String>) {
    let mut is_terminal = false;
    let mut active_app = None;
    for placement in session.tabs().iter().flat_map(|tab| tab.placements()) {
        let (app, nodes): (&str, &[ViewNode]) = match placement.content() {
            PlacementContent::Ready { app, nodes } => (app, nodes),
            PlacementContent::FailedInstance { app, nodes, .. } => (app, nodes),
            PlacementContent::Unavailable { app } => (app, &[]),
            _ => continue,
        };
        if active_app.is_none() {
            active_app = Some(app.to_owned());
        }
        if app.contains("terminal")
            || nodes.iter().any(|node| {
                matches!(
                    node.widget,
                    Widget::Terminal { .. } | Widget::TerminalView { .. }
                )
            })
        {
            is_terminal = true;
        }
    }
    (is_terminal, active_app)
}

fn session_state_glyph(session: &SessionFrame) -> Glyph {
    let mut placements = session.tabs().iter().flat_map(|tab| tab.placements());
    if placements.clone().any(|placement| {
        matches!(
            placement.content(),
            PlacementContent::FailedInstance { .. }
                | PlacementContent::Incompatible { .. }
                | PlacementContent::Unavailable { .. }
        )
    }) {
        return failed_glyph();
    }
    for mark in [
        LinkMark::ErrorSquare,
        LinkMark::Bar,
        LinkMark::DimRing,
        LinkMark::HollowRing,
        LinkMark::FilledDot,
    ] {
        if placements.any(|placement| placement.link().mark() == mark) {
            return link_glyph(mark);
        }
    }
    Glyph {
        shape: GlyphShape::Ring,
        hue: state::IDLE,
    }
}

/// Waiting or inline-failure status line of one project's session create.
///
/// TBD: exact inline error presentation is open in 07-projects.md; the
/// patterns.md `failed · <code>` form and opaque host-supplied code are
/// interim.
pub(crate) fn session_create_status(state: &SessionCreateFrame) -> Option<DialogStatus> {
    if state.pending() {
        return Some(DialogStatus {
            glyph: waiting_glyph(),
            copy: SESSION_CREATING_COPY.to_owned(),
            failed: false,
        });
    }
    state.code().map(|code| DialogStatus {
        glyph: failed_glyph(),
        copy: format!("failed · {code}"),
        failed: true,
    })
}

#[cfg(test)]
#[path = "projects_tests.rs"]
mod tests;
