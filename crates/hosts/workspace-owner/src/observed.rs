//! The `/instances` and `/projects` state observed at the arbitration
//! point of one action (WSPC-33).

use lattice_sync_state::Node;
use lattice_workspace::is_valid_id_encoding;

/// Read-only view of the worker state one action validates against.
///
/// `directory` is the confirmed `/instances` root map, or `None` when the
/// directory is not registered. `has_project` answers membership in the
/// worker's project set (IR-21); it sees only ID-25 encodings.
pub struct Observed<'a> {
    directory: Option<&'a Node>,
    has_project: &'a dyn Fn(&str) -> bool,
}

/// The directory facts one attach needs.
pub(crate) struct DirectoryRecord<'a> {
    pub(crate) closing: bool,
    pub(crate) pane: bool,
    pub(crate) project: Option<&'a str>,
}

impl<'a> Observed<'a> {
    /// A view over the `/instances` root and the project set membership.
    pub fn new(directory: Option<&'a Node>, has_project: &'a dyn Fn(&str) -> bool) -> Self {
        Self {
            directory,
            has_project,
        }
    }

    /// Whether `project` is a valid ID-25 encoding naming a project of the
    /// set (WSR-15 `unknown_project` row).
    pub(crate) fn has_project(&self, project: &str) -> bool {
        is_valid_id_encoding(project) && (self.has_project)(project)
    }

    /// The directory record of `iid`; `None` when the encoding violates
    /// ID-25 or no record is present (WSR-15 `unknown_instance` row).
    pub(crate) fn instance(&self, iid: &str) -> Option<DirectoryRecord<'a>> {
        if !is_valid_id_encoding(iid) {
            return None;
        }
        let Some(Node::Map(records)) = self.directory else {
            return None;
        };
        let Node::Object(record) = records.get(iid)? else {
            return None;
        };
        let text = |name: &str| match record.fields.get(name) {
            Some(Node::String(value)) => Some(value.as_str()),
            _ => None,
        };
        Some(DirectoryRecord {
            closing: text("phase") == Some("closing"),
            pane: text("mode") == Some("pane"),
            project: text("project"),
        })
    }
}
