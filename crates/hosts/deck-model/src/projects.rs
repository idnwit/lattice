//! Render-independent project and session tree projection.

use std::collections::BTreeMap;

use crate::extract::{ProjectData, WorkspaceData};

/// One worker's project tree: known project rows in ascending `created`
/// order, then synthetic rows of project ids absent from `/projects` in
/// ascending id order (PS-19).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectTree {
    rows: Vec<ProjectTreeRow>,
}

impl ProjectTree {
    /// Rows in deterministic display order.
    pub fn rows(&self) -> &[ProjectTreeRow] {
        &self.rows
    }

    /// Whether the tree has no row at all.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// One row of the project tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectTreeRow {
    /// A confirmed `/projects` record, present even when it has no sessions.
    Known(KnownProjectRow),
    /// The synthetic row of one project id referenced by `/workspace` but
    /// absent from `/projects` (PS-19).
    Unknown(UnknownProjectRow),
}

impl ProjectTreeRow {
    /// Project id the row carries.
    pub fn id(&self) -> &str {
        match self {
            Self::Known(row) => row.id(),
            Self::Unknown(row) => row.id(),
        }
    }

    /// Sessions nested beneath this row in `/workspace` order.
    pub fn sessions(&self) -> &[ProjectTreeSession] {
        match self {
            Self::Known(row) => row.sessions(),
            Self::Unknown(row) => row.sessions(),
        }
    }

    /// Whether this is a synthetic row of an absent project record.
    pub fn is_unknown(&self) -> bool {
        matches!(self, Self::Unknown(_))
    }
}

/// A confirmed project row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownProjectRow {
    id: String,
    name: String,
    folder: String,
    sessions: Vec<ProjectTreeSession>,
}

impl KnownProjectRow {
    /// Project id.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Display name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Canonical project folder on the worker.
    pub fn folder(&self) -> &str {
        &self.folder
    }

    /// Sessions nested beneath this row in `/workspace` order.
    pub fn sessions(&self) -> &[ProjectTreeSession] {
        &self.sessions
    }
}

/// A synthetic row carrying only the absent project id and its sessions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownProjectRow {
    id: String,
    sessions: Vec<ProjectTreeSession>,
}

impl UnknownProjectRow {
    /// Absent project id carried by the row (PS-19).
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Sessions nested beneath this row in `/workspace` order.
    pub fn sessions(&self) -> &[ProjectTreeSession] {
        &self.sessions
    }
}

/// Session summary inside the project tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectTreeSession {
    id: String,
    title: String,
}

impl ProjectTreeSession {
    /// Worker-allocated session id.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Display title.
    pub fn title(&self) -> &str {
        &self.title
    }
}

/// Projects the confirmed per-worker state into the deterministic tree.
///
/// Unknown-row ordering uses the opaque project id's byte order. This is a
/// deck-local deterministic choice inside the freedom PS-19 leaves after
/// "ordered after known projects".
pub(crate) fn project_tree(
    projects: &BTreeMap<String, ProjectData>,
    workspace: &WorkspaceData,
) -> ProjectTree {
    let mut known: Vec<(u64, KnownProjectRow)> = projects
        .iter()
        .map(|(id, project)| {
            (
                project.created,
                KnownProjectRow {
                    id: id.clone(),
                    name: project.name.clone(),
                    folder: project.folder.clone(),
                    sessions: Vec::new(),
                },
            )
        })
        .collect();
    known.sort_by(|(left_created, left), (right_created, right)| {
        left_created
            .cmp(right_created)
            .then_with(|| left.id.cmp(&right.id))
    });
    let mut known: Vec<KnownProjectRow> = known.into_iter().map(|(_, row)| row).collect();
    let positions: BTreeMap<String, usize> = known
        .iter()
        .enumerate()
        .map(|(index, row)| (row.id.clone(), index))
        .collect();
    let mut unknown: BTreeMap<String, UnknownProjectRow> = BTreeMap::new();
    for session in &workspace.sessions {
        let summary = ProjectTreeSession {
            id: session.id.clone(),
            title: session.title.clone(),
        };
        if let Some(index) = positions.get(session.project.as_str()) {
            known[*index].sessions.push(summary);
        } else {
            unknown
                .entry(session.project.clone())
                .or_insert_with(|| UnknownProjectRow {
                    id: session.project.clone(),
                    sessions: Vec::new(),
                })
                .sessions
                .push(summary);
        }
    }
    let rows = known
        .into_iter()
        .map(ProjectTreeRow::Known)
        .chain(unknown.into_values().map(ProjectTreeRow::Unknown))
        .collect();
    ProjectTree { rows }
}
