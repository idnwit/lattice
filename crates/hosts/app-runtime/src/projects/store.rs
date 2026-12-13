//! The durable project store file (PJ-37, PJ-42, PJ-43).

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use lattice_app_host::ProjectId;
use lattice_sync_state::{Node, ObjectNode};
use lattice_workspace::{
    PRJ_MAX_FOLDER_BYTES, PRJ_MAX_NAME_BYTES, PRJ_MAX_PROJECTS, validate_projects_v1,
};
use serde::Deserialize;
use thiserror::Error;

/// Filename of the project store in the worker data dir (`PRJ_STORE_FILE`
/// of PJ-37).
pub const PRJ_STORE_FILE: &str = "projects.toml";

/// Max bytes of the store file (`PRJ_STORE_MAX_BYTES` of PJ-44):
/// `PRJ_MAX_PROJECTS` records with every field at its bound, each byte
/// TOML-escaped at its widest (`\uXXXX`), plus the keys and quotes.
pub const PRJ_STORE_MAX_BYTES: usize =
    PRJ_MAX_PROJECTS * (RECORD_SYNTAX_BYTES + TOML_ESCAPE_BYTES * RECORD_FIELD_BYTES);

/// Widest TOML escape of one byte.
const TOML_ESCAPE_BYTES: usize = 6;

/// The id, name, and folder of one record at their bounds.
const RECORD_FIELD_BYTES: usize = ID_ENCODING_BYTES + PRJ_MAX_NAME_BYTES + PRJ_MAX_FOLDER_BYTES;

/// Bytes of a project id's wire encoding (ID-25).
const ID_ENCODING_BYTES: usize = 32;

/// Headers, keys, quotes, and newlines of one record, rounded up.
const RECORD_SYNTAX_BYTES: usize = 64;

/// Failure to load the project store at start; the worker stops (PJ-42).
#[derive(Debug, Error)]
pub enum ProjectStoreError {
    /// The store file exists but cannot be read.
    #[error("project store {path} unreadable: {source}")]
    Io {
        /// The store file.
        path: PathBuf,
        /// The read failure.
        source: io::Error,
    },
    /// The store file is larger than [`PRJ_STORE_MAX_BYTES`] (PJ-44).
    #[error("project store exceeds {PRJ_STORE_MAX_BYTES} bytes")]
    TooLarge,
    /// The store file is not the store's TOML shape.
    #[error("project store does not parse")]
    Parse,
    /// The records fail the `/projects` whole-tree validation (PJ-24).
    #[error("project store fails the /projects validation")]
    Invalid,
}

impl ProjectStoreError {
    /// Stable machine-readable code for logs and exit lines.
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Io { .. } => "project_store.io",
            Self::TooLarge => "project_store.too_large",
            Self::Parse => "project_store.parse",
            Self::Invalid => "project_store.invalid",
        }
    }
}

/// The worker's loaded project records: the `/projects` tree a restarted
/// worker serves by snapshot (PJ-41) and the project set sessions and
/// pane instances bind (WSPC-36, IR-21).
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectStore {
    tree: Node,
    ids: BTreeSet<ProjectId>,
}

impl ProjectStore {
    /// Loads `PRJ_STORE_FILE` from `data_dir`; an absent file is an empty
    /// project map (PJ-43).
    ///
    /// # Errors
    ///
    /// A file that cannot be read, does not parse, or fails the whole-tree
    /// validation (PJ-42); it is never silently discarded.
    pub fn load(data_dir: &Path) -> Result<Self, ProjectStoreError> {
        let path = data_dir.join(PRJ_STORE_FILE);
        let text = match read_bounded(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            Err(error) if error.kind() == io::ErrorKind::FileTooLarge => {
                return Err(ProjectStoreError::TooLarge);
            }
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                return Err(ProjectStoreError::Parse);
            }
            Err(source) => return Err(ProjectStoreError::Io { path, source }),
        };
        let file: StoreFile = toml::from_str(&text).map_err(|_| ProjectStoreError::Parse)?;
        Self::from_records(file.projects)
    }

    fn from_records(records: Vec<StoreRecord>) -> Result<Self, ProjectStoreError> {
        let mut map = BTreeMap::new();
        let mut ids = BTreeSet::new();
        for record in records {
            let id = ProjectId::new(&record.id).ok_or(ProjectStoreError::Invalid)?;
            if !ids.insert(id) {
                return Err(ProjectStoreError::Invalid);
            }
            map.insert(record.id, project_node(record.name, record.folder));
        }
        let tree = Node::Map(map);
        if !validate_projects_v1(&tree) {
            return Err(ProjectStoreError::Invalid);
        }
        Ok(Self { tree, ids })
    }

    /// The `/projects` root map (PJ-9).
    pub(crate) const fn tree(&self) -> &Node {
        &self.tree
    }

    /// The project ids the store holds.
    pub(crate) const fn ids(&self) -> &BTreeSet<ProjectId> {
        &self.ids
    }
}

/// One `project` record object (PJ-16, PJ-17).
fn project_node(name: String, folder: String) -> Node {
    Node::Object(ObjectNode {
        type_name: "project".to_owned(),
        fields: BTreeMap::from([
            ("name".to_owned(), Node::String(name)),
            ("folder".to_owned(), Node::String(folder)),
        ]),
    })
}

/// The store file: one `[[projects]]` table per record.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoreFile {
    #[serde(default)]
    projects: Vec<StoreRecord>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoreRecord {
    id: String,
    name: String,
    folder: String,
}

/// Reads at most [`PRJ_STORE_MAX_BYTES`] of `path` as UTF-8; a longer file
/// is `FileTooLarge` and is never read whole (PJ-44).
fn read_bounded(path: &Path) -> io::Result<String> {
    let file = std::fs::File::open(path)?;
    let limit = u64::try_from(PRJ_STORE_MAX_BYTES).unwrap_or(u64::MAX);
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() > PRJ_STORE_MAX_BYTES {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    String::from_utf8(bytes).map_err(|_| io::ErrorKind::InvalidData.into())
}
