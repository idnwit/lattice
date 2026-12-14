//! Project and session tree descriptions of `docs/specs/ui/07-projects.md`.

use lattice_deck_model::{ProjectTree, ProjectTreeRow};

/// Interim PS-7 empty-state title.
///
/// TBD: what is the empty-tree copy? `No projects yet` is interim.
pub(crate) const EMPTY_TITLE: &str = "No projects yet";

/// Interim PS-7 empty-state detail.
///
/// TBD: what is the empty-tree copy? This detail is interim.
pub(crate) const EMPTY_DETAIL: &str = "Add a project to hold sessions";

/// One session row nested under its project (PS-3, PS-5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProjectSessionDesc {
    /// Session id, for selectors.
    pub(crate) id: String,
    /// Session title.
    pub(crate) title: String,
}

/// One project row of the tree (PS-2, PS-4, PS-19).
#[derive(Clone, Debug, PartialEq, Eq)]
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
}

/// What the worker panel's project section shows.
#[derive(Clone, Debug, PartialEq, Eq)]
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
/// replica never flashes it.
pub(crate) fn describe_projects(tree: &ProjectTree, confirmed: bool) -> ProjectsBody {
    if !confirmed {
        return ProjectsBody::Hidden;
    }
    if tree.is_empty() {
        return ProjectsBody::Empty;
    }
    ProjectsBody::Rows(tree.rows().iter().map(describe_row).collect())
}

fn describe_row(row: &ProjectTreeRow) -> ProjectRowDesc {
    let sessions = row
        .sessions()
        .iter()
        .map(|session| ProjectSessionDesc {
            id: session.id().to_owned(),
            title: session.title().to_owned(),
        })
        .collect();
    match row {
        ProjectTreeRow::Known(known) => ProjectRowDesc {
            id: known.id().to_owned(),
            name: known.name().to_owned(),
            folder: Some(known.folder().to_owned()),
            synthetic: false,
            sessions,
        },
        // TBD: what label does a synthetic project row show (PS-19)? The
        // opaque project id is interim copy.
        ProjectTreeRow::Unknown(unknown) => ProjectRowDesc {
            id: unknown.id().to_owned(),
            name: unknown.id().to_owned(),
            folder: None,
            synthetic: true,
            sessions,
        },
    }
}

#[cfg(test)]
#[path = "projects_tests.rs"]
mod tests;
