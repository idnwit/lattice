//! The durable project store file (PJ-37 to PJ-44): bounded atomic loads
//! at start and atomic writes before every `/projects` delta (PJ-38,
//! PJ-39).

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use lattice_app_host::ProjectId;
use lattice_sync_state::{Node, ObjectNode};
use lattice_workspace::{
    PRJ_MAX_FOLDER_BYTES, PRJ_MAX_NAME_BYTES, PRJ_MAX_PROJECTS, validate_projects_v1,
};
use serde::{Deserialize, Serialize};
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
    dir: PathBuf,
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
        Self::from_records(data_dir.to_path_buf(), file.projects)
    }

    fn from_records(dir: PathBuf, records: Vec<StoreRecord>) -> Result<Self, ProjectStoreError> {
        let mut map = BTreeMap::new();
        let mut ids = BTreeSet::new();
        for record in records {
            let id = ProjectId::new(&record.id).ok_or(ProjectStoreError::Invalid)?;
            if !ids.insert(id) {
                return Err(ProjectStoreError::Invalid);
            }
            #[expect(
                clippy::cast_precision_loss,
                reason = "created is validated against 2^53, exactly representable in f64"
            )]
            let created = record.created as f64;
            map.insert(record.id, project_node(record.name, record.folder, created));
        }
        let tree = Node::Map(map);
        if !validate_projects_v1(&tree) {
            return Err(ProjectStoreError::Invalid);
        }
        Ok(Self { dir, tree, ids })
    }

    /// The `/projects` root map (PJ-9).
    pub(crate) const fn tree(&self) -> &Node {
        &self.tree
    }

    /// The project ids the store holds.
    pub(crate) const fn ids(&self) -> &BTreeSet<ProjectId> {
        &self.ids
    }

    /// The bound folder paths keyed by project id encoding (PR-10).
    pub(crate) fn folders(&self) -> BTreeMap<String, String> {
        let mut folders = BTreeMap::new();
        let Node::Map(entries) = &self.tree else {
            return folders;
        };
        for (id, record) in entries {
            if let Node::Object(object) = record
                && let Some(Node::String(folder)) = object.fields.get("folder")
            {
                folders.insert(id.clone(), folder.clone());
            }
        }
        folders
    }

    /// The record count (PJ-23, row 7 of PJR-9).
    pub(crate) fn len(&self) -> usize {
        self.ids.len()
    }

    /// Whether a record carries `name` byte-for-byte (PJ-47, row 8 of
    /// PJR-9).
    pub(crate) fn has_name(&self, name: &str) -> bool {
        self.has_name_except(None, name)
    }

    /// Whether a record other than `id` carries `name` byte-for-byte (PJ-47,
    /// row 4 of `project.rename`).
    pub(crate) fn has_other_name(&self, id: &ProjectId, name: &str) -> bool {
        self.has_name_except(Some(id.as_str()), name)
    }

    fn has_name_except(&self, except: Option<&str>, name: &str) -> bool {
        let Node::Map(entries) = &self.tree else {
            return false;
        };
        entries.iter().any(|(key, record)| {
            if except == Some(key.as_str()) {
                return false;
            }
            let Node::Object(object) = record else {
                return false;
            };
            object.fields.get("name") == Some(&Node::String(name.to_owned()))
        })
    }

    /// The current display `name` of `id`, if present.
    pub(crate) fn name_of(&self, id: &ProjectId) -> Option<&str> {
        let Node::Map(entries) = &self.tree else {
            return None;
        };
        let Node::Object(object) = entries.get(id.as_str())? else {
            return None;
        };
        match object.fields.get("name") {
            Some(Node::String(name)) => Some(name.as_str()),
            _ => None,
        }
    }

    /// The highest `created` ordinal in the store, zero when empty; the
    /// next create assigns one more (PJ-45).
    pub(crate) fn max_created(&self) -> u64 {
        let Node::Map(entries) = &self.tree else {
            return 0;
        };
        entries
            .values()
            .filter_map(|record| {
                let Node::Object(object) = record else {
                    return None;
                };
                match object.fields.get("created") {
                    Some(Node::Number(created)) => Some(created.get() as u64),
                    _ => None,
                }
            })
            .max()
            .unwrap_or(0)
    }

    /// The candidate store with one more record, revalidated against the
    /// whole-tree rules; nothing is written yet (PJ-39).
    pub(crate) fn inserted(
        &self,
        id: &ProjectId,
        name: &str,
        folder: &str,
        created: u64,
    ) -> Result<Self, ProjectStoreError> {
        let mut candidate = self.clone();
        let Node::Map(entries) = &mut candidate.tree else {
            return Err(ProjectStoreError::Invalid);
        };
        #[expect(
            clippy::cast_precision_loss,
            reason = "created is validated against 2^53, exactly representable in f64"
        )]
        let ordinal = created as f64;
        entries.insert(
            id.as_str().to_owned(),
            project_node(name.to_owned(), folder.to_owned(), ordinal),
        );
        candidate.ids.insert(id.clone());
        if !validate_projects_v1(&candidate.tree) {
            return Err(ProjectStoreError::Invalid);
        }
        Ok(candidate)
    }

    /// The candidate store with `id`'s `name` updated, revalidated against
    /// the whole-tree rules; nothing is written yet (PJ-34, PJ-39).
    pub(crate) fn renamed(&self, id: &ProjectId, name: &str) -> Result<Self, ProjectStoreError> {
        let mut candidate = self.clone();
        let Node::Map(entries) = &mut candidate.tree else {
            return Err(ProjectStoreError::Invalid);
        };
        let Some(Node::Object(object)) = entries.get_mut(id.as_str()) else {
            return Err(ProjectStoreError::Invalid);
        };
        object
            .fields
            .insert("name".to_owned(), Node::String(name.to_owned()));
        if !validate_projects_v1(&candidate.tree) {
            return Err(ProjectStoreError::Invalid);
        }
        Ok(candidate)
    }

    /// The candidate store with `id` removed, revalidated against the
    /// whole-tree rules; nothing is written yet (PJ-52, PJ-39).
    pub(crate) fn removed(&self, id: &ProjectId) -> Result<Self, ProjectStoreError> {
        let mut candidate = self.clone();
        let Node::Map(entries) = &mut candidate.tree else {
            return Err(ProjectStoreError::Invalid);
        };
        entries.remove(id.as_str());
        candidate.ids.remove(id);
        if !validate_projects_v1(&candidate.tree) {
            return Err(ProjectStoreError::Invalid);
        }
        Ok(candidate)
    }

    /// Atomically writes the store file in the PAIR-18 way: a temporary
    /// file in the same directory, fully written and synced, renamed over
    /// the old one (PJ-38). A failure leaves the old file untouched.
    pub(crate) fn write(&self) -> io::Result<()> {
        let text = self.to_toml()?;
        crate::atomic::write_atomic(&self.dir, PRJ_STORE_FILE, text.as_bytes())
    }

    /// The serialized store: one `[[projects]]` table per record, ordered
    /// by id for a stable file. Every store tree passed the whole-tree
    /// validation at load or insertion, so extraction cannot fail; a
    /// violation still errors rather than writing a lossy file.
    fn to_toml(&self) -> io::Result<String> {
        let corrupt = || io::Error::new(io::ErrorKind::InvalidData, "project store tree lossy");
        let Node::Map(entries) = &self.tree else {
            return Err(corrupt());
        };
        let mut records = Vec::with_capacity(entries.len());
        for (id, record) in entries {
            let Node::Object(object) = record else {
                return Err(corrupt());
            };
            let (Some(Node::String(name)), Some(Node::String(folder)), Some(Node::Number(created))) = (
                object.fields.get("name"),
                object.fields.get("folder"),
                object.fields.get("created"),
            ) else {
                return Err(corrupt());
            };
            records.push(OutRecord {
                id: id.clone(),
                name: name.clone(),
                folder: folder.clone(),
                created: created.get() as u64,
            });
        }
        let file = OutFile { projects: records };
        toml::to_string(&file).map_err(|_| corrupt())
    }
}

/// One `project` record object (PJ-16, PJ-17).
#[expect(
    clippy::expect_used,
    reason = "callers pass a finite ordinal bounded by the validated project store"
)]
pub(crate) fn project_node(name: String, folder: String, created: f64) -> Node {
    Node::Object(ObjectNode {
        type_name: "project".to_owned(),
        fields: BTreeMap::from([
            ("name".to_owned(), Node::String(name)),
            ("folder".to_owned(), Node::String(folder)),
            (
                "created".to_owned(),
                Node::number(created).expect("created ordinal is finite"),
            ),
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
    created: u64,
}

/// Serialization mirror of [`StoreRecord`].
#[derive(Serialize)]
struct OutFile {
    projects: Vec<OutRecord>,
}

/// Serialization mirror of one record.
#[derive(Serialize)]
struct OutRecord {
    id: String,
    name: String,
    folder: String,
    created: u64,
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
