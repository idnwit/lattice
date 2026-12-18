//! The worker project records of `docs/specs/app_sdk/14-project.md` and the
//! canonical postcard payloads of `14-project-rpc.md`: the `/projects`
//! stream name, its bounds, its `project` object schema, its
//! schema-version-1 registry and whole-tree validator (PJ-24), and the
//! `project.create` request, response, and error (PJR-1 to PJR-8).

use std::path::Path;

use lattice_sync_state::{
    FieldType, Node, NodeKind, ObjectNode, ObjectSchema, Registry, StreamValidator,
};
use serde::{Deserialize, Serialize};

use crate::id::is_valid_id_encoding;

/// The worker's single project stream name (PJ-8).
pub const PROJECTS_STREAM: &str = "/projects";

/// Method name of project creation: request [`ProjectCreateRequest`],
/// response [`ProjectCreateResponse`].
pub const METHOD_PROJECT_CREATE: &str = "project.create";

/// Method name of project rename: request [`ProjectRenameRequest`],
/// response [`ProjectRenameResponse`].
pub const METHOD_PROJECT_RENAME: &str = "project.rename";

/// Method name of project remove: request [`ProjectRemoveRequest`],
/// response [`ProjectRemoveResponse`].
pub const METHOD_PROJECT_REMOVE: &str = "project.remove";

/// Max records in the `/projects` map (`PRJ_MAX_PROJECTS`).
///
/// One engineer's projects on one worker; 256 matches the instance
/// directory bound and keeps one snapshot small.
pub const PRJ_MAX_PROJECTS: usize = 256;

/// Max bytes of `name` (`PRJ_MAX_NAME_BYTES`), the workspace title bound.
pub const PRJ_MAX_NAME_BYTES: usize = 256;

/// Max bytes of `folder` (`PRJ_MAX_FOLDER_BYTES`), the Linux `PATH_MAX`.
pub const PRJ_MAX_FOLDER_BYTES: usize = 4096;

/// Request of `project.create`, fields in table order (PJR-2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectCreateRequest {
    /// Display name.
    pub name: String,
    /// Requested project folder on the worker.
    pub folder: String,
}

/// Request of `project.rename`, fields in table order (PJR-2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRenameRequest {
    /// Id of the project to rename, in the encoding of ID-25 (PJ-35).
    pub project: String,
    /// New display name.
    pub name: String,
}

/// Request of `project.remove`, fields in table order (PJR-2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRemoveRequest {
    /// Id of the project to remove, in the encoding of ID-25 (PJ-35).
    pub project: String,
}

/// Response of `project.create`; variant order is normative and
/// append-only (PJR-4, PJR-5).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectCreateResponse {
    /// The new project id in the encoding of ID-25 (PJ-35).
    Ok(String),
    /// Application-level rejection.
    Error(ProjectError),
}

/// Response of `project.rename`; variant order is normative and
/// append-only (PJR-4, PJR-5). The `ok` payload is unit with no
/// bytes after the variant tag (PJR-2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectRenameResponse {
    /// Rename applied.
    Ok,
    /// Application-level rejection.
    Error(ProjectError),
}

/// Response of `project.remove`; variant order is normative and
/// append-only (PJR-4, PJR-5). The `ok` payload is unit with no
/// bytes after the variant tag (PJR-2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectRemoveResponse {
    /// Remove applied.
    Ok,
    /// Application-level rejection.
    Error(ProjectError),
}

/// Application error of every project method (PJR-8). Variant order is
/// normative byte-for-byte and append-only: `0 = invalid_folder`,
/// `1 = folder_denied`, `2 = bounds_exceeded`, `3 = duplicate_name`,
/// `4 = unknown_project`, `5 = has_sessions`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectError {
    /// `folder` is not absolute, does not exist, or is not a directory.
    InvalidFolder,
    /// The canonical folder lies outside the configured worker roots.
    FolderDenied,
    /// A field or the resulting map would exceed the project bounds.
    BoundsExceeded,
    /// `name` equals an existing project name byte-for-byte (PJ-47).
    DuplicateName,
    /// `project` violates ID-25 encoding or is absent from `/projects`.
    UnknownProject,
    /// At least one session in `/workspace` currently references `project`.
    HasSessions,
}

/// Object schema of one project record: type `project` with the required
/// `name` and `folder` strings and the `created` number (PJ-17).
pub(crate) struct ProjectSchema;

impl ObjectSchema for ProjectSchema {
    fn type_name(&self) -> &'static str {
        "project"
    }

    fn fields(&self) -> &'static [(&'static str, FieldType)] {
        &[
            ("name", FieldType::Required(NodeKind::String)),
            ("folder", FieldType::Required(NodeKind::String)),
            ("created", FieldType::Required(NodeKind::Number)),
        ]
    }
}

/// The whole-tree validator of the `/projects` family at schema version 1
/// (PJ-24), as a [`StreamValidator`] for registry registration.
pub(crate) struct ProjectsValidatorV1;

impl StreamValidator for ProjectsValidatorV1 {
    fn validate(&self, root: &Node) -> bool {
        validate_projects_v1(root)
    }
}

/// The `/projects` stream family's schema-version-1 registry (PJ-24).
pub fn projects_registry_v1() -> Registry {
    Registry::new()
        .with_object(ProjectSchema)
        .with_stream_validator(ProjectsValidatorV1)
}

/// Schema-version-1 whole-tree validation of `/projects` (PJ-24): a root
/// map keyed by valid project ids, `project` objects with exactly `name`
/// and `folder` strings and the `created` number, an absolute `folder`
/// checked textually, a positive finite integer `created` no greater than
/// 2^53 (PJ-45), `name` and `created` unique byte-for-byte across the map
/// (PJ-47), and every bound. It never inspects the disk (PJ-25).
pub fn validate_projects_v1(root: &Node) -> bool {
    let Node::Map(entries) = root else {
        return false;
    };
    if entries.len() > PRJ_MAX_PROJECTS {
        return false;
    }
    let mut names = std::collections::BTreeSet::new();
    let mut ordinals = std::collections::BTreeSet::new();
    entries.iter().all(|(id, record)| {
        is_valid_id_encoding(id)
            && valid_record(record)
            && record_text(record, "name").is_some_and(|name| names.insert(name.to_owned()))
            && record_created(record).is_some_and(|created| ordinals.insert(created.to_bits()))
    })
}

/// The validated `created` ordinal of one record: positive, finite,
/// integer-valued, no greater than 2^53 (PJ-45).
fn record_created(node: &Node) -> Option<f64> {
    let Node::Object(object) = node else {
        return None;
    };
    match object.fields.get("created") {
        Some(Node::Number(created)) => {
            let value = created.get();
            (value >= 1.0
                && value.is_finite()
                && value.fract() == 0.0
                && value <= f64::powi(2.0, 53))
            .then_some(value)
        }
        _ => None,
    }
}

fn record_text<'a>(node: &'a Node, field: &str) -> Option<&'a str> {
    let Node::Object(object) = node else {
        return None;
    };
    text(object, field)
}

fn valid_record(node: &Node) -> bool {
    let Node::Object(object) = node else {
        return false;
    };
    let (Some(name), Some(folder)) = (text(object, "name"), text(object, "folder")) else {
        return false;
    };
    object.type_name == "project"
        && object.fields.len() == 3
        && name.len() <= PRJ_MAX_NAME_BYTES
        && folder.len() <= PRJ_MAX_FOLDER_BYTES
        && Path::new(folder).is_absolute()
        && record_created(node).is_some()
}

fn text<'a>(object: &'a ObjectNode, name: &str) -> Option<&'a str> {
    match object.fields.get(name) {
        Some(Node::String(text)) => Some(text),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
