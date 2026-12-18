use std::cmp::Ordering;
use std::collections::BTreeMap;

use lattice_sync_state::{
    DomainNode, DomainType, FieldType, Node, NodeKind, ObjectNode, ObjectSchema, Registry,
    StreamValidator, decode_node, encode_node,
};
use serde::{Deserialize, Serialize};

use crate::error::FilesError;
use crate::path::validate_entry_name;
use crate::path::validate_rel_path;
use crate::port::{FsDirListing, FsEntry, FsEntryKind};

/// Exact object type name of files-manager instance state.
pub const FILES_TYPE_NAME: &str = "files_state";
/// Domain type name of the directory listing snapshot map.
pub(crate) const FILES_TREE_DOMAIN: &str = "dev.lattice.files.tree";
/// Domain encoding version of [`FILES_TREE_DOMAIN`].
pub(crate) const FILES_TREE_VERSION: u32 = 1;
/// Schema version of the files-manager instance-state family.
pub const SCHEMA_VERSION: u32 = 1;
/// Maximum simultaneously expanded subdirectories (excluding root).
pub(crate) const FILES_MAX_EXPANDED_DIRS: usize = 64;
const FILES_MAX_ENTRIES_PER_DIR: usize = 512;
pub(crate) const FILES_MAX_ERROR_BYTES: usize = 256;
const FILES_MAX_TREE_PAYLOAD_BYTES: usize = 512 * 1024;

/// Sorted, bounded directory listing stored inside [`FilesState`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirSnapshot {
    /// Directory entries sorted folders-first, then ascending by name.
    pub entries: Vec<FsEntry>,
    /// Whether the worker truncated results or entry count reached [`FILES_MAX_ENTRIES_PER_DIR`].
    pub truncated: bool,
}

/// Validated state of the read-only `dev.lattice.files` project instance.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilesState {
    pub(crate) expanded: Vec<String>,
    pub(crate) dirs: BTreeMap<String, DirSnapshot>,
    pub(crate) selected: String,
    pub(crate) error: String,
}

impl FilesState {
    #[must_use]
    pub(crate) fn initial() -> Self {
        Self::default()
    }

    /// Canonical sorted relative paths of expanded subdirectories.
    #[must_use]
    pub fn expanded(&self) -> &[String] {
        &self.expanded
    }

    /// Cached directory listings keyed by `RelPath` (`""` for project root).
    #[must_use]
    pub fn dirs(&self) -> &BTreeMap<String, DirSnapshot> {
        &self.dirs
    }

    /// Currently selected relative path, if any.
    #[must_use]
    pub fn selected(&self) -> Option<&str> {
        (!self.selected.is_empty()).then_some(self.selected.as_str())
    }

    /// Last bounded directory-read error notice, if any.
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        (!self.error.is_empty()).then_some(self.error.as_str())
    }

    /// Root state node encoding for `lattice-sync-state`.
    #[must_use]
    pub fn to_node(&self) -> Node {
        let payload = encode_dirs_domain(&self.dirs).unwrap_or_default();
        let expanded = self
            .expanded
            .iter()
            .map(|path| Node::string(path))
            .collect();
        let mut fields = BTreeMap::new();
        fields.insert("error".to_owned(), Node::string(&self.error));
        fields.insert("expanded".to_owned(), Node::List(expanded));
        fields.insert("selected".to_owned(), Node::string(&self.selected));
        fields.insert(
            "tree".to_owned(),
            Node::Domain(DomainNode {
                type_name: FILES_TREE_DOMAIN.to_owned(),
                version: FILES_TREE_VERSION,
                payload,
            }),
        );
        Node::Object(ObjectNode {
            type_name: FILES_TYPE_NAME.to_owned(),
            fields,
        })
    }

    pub(crate) fn is_valid(&self) -> bool {
        valid_expanded(&self.expanded)
            && self.error.len() <= FILES_MAX_ERROR_BYTES
            && valid_selected(&self.selected)
            && valid_dirs_map(&self.dirs, &self.expanded)
            && encode_dirs_domain(&self.dirs)
                .is_some_and(|bytes| bytes.len() <= FILES_MAX_TREE_PAYLOAD_BYTES)
    }
}

/// Registry for schema version 1 of `dev.lattice.files`.
#[must_use]
pub fn files_registry() -> Registry {
    Registry::new()
        .with_domain(FilesTreeDomain)
        .with_object(FilesObjectSchema)
        .with_stream_validator(FilesStreamValidator)
}

/// Canonical postcard `Node` encoding of a validated [`FilesState`].
#[must_use]
pub fn encode_files_state(state: &FilesState) -> Vec<u8> {
    encode_node(&state.to_node())
}

/// Decodes and validates committed state bytes against `files_registry`.
///
/// # Errors
///
/// [`FilesError::InvalidState`] when malformed, non-canonical, or invalid.
pub fn decode_files_state(bytes: &[u8]) -> Result<FilesState, FilesError> {
    let node = decode_node(bytes, &files_registry()).map_err(|_| FilesError::InvalidState)?;
    state_from_node(&node).ok_or(FilesError::InvalidState)
}

pub(crate) fn normalize_listing(listing: FsDirListing) -> Result<DirSnapshot, FilesError> {
    for entry in &listing.entries {
        validate_entry_name(&entry.name)?;
    }
    let mut entries = listing.entries;
    entries.sort_by(compare_entries);
    entries.dedup_by(|a, b| a.name == b.name);
    let mut truncated = listing.truncated;
    if entries.len() > FILES_MAX_ENTRIES_PER_DIR {
        entries.truncate(FILES_MAX_ENTRIES_PER_DIR);
        truncated = true;
    }
    Ok(DirSnapshot { entries, truncated })
}

fn compare_entries(left: &FsEntry, right: &FsEntry) -> Ordering {
    let left_rank = u8::from(left.kind != FsEntryKind::Dir);
    let right_rank = u8::from(right.kind != FsEntryKind::Dir);
    left_rank
        .cmp(&right_rank)
        .then_with(|| left.name.cmp(&right.name))
}

fn encode_dirs_domain(dirs: &BTreeMap<String, DirSnapshot>) -> Option<Vec<u8>> {
    postcard::to_allocvec(dirs).ok()
}

fn decode_dirs_domain(payload: &[u8]) -> Option<BTreeMap<String, DirSnapshot>> {
    if payload.len() > FILES_MAX_TREE_PAYLOAD_BYTES {
        return None;
    }
    let dirs: BTreeMap<String, DirSnapshot> = postcard::from_bytes(payload).ok()?;
    if dirs.len() > FILES_MAX_EXPANDED_DIRS + 1 {
        return None;
    }
    for (path, snap) in &dirs {
        validate_rel_path(path).ok()?;
        validate_dir_snapshot(snap)?;
    }
    let reencoded = encode_dirs_domain(&dirs)?;
    (reencoded.as_slice() == payload).then_some(dirs)
}

fn validate_dir_snapshot(snap: &DirSnapshot) -> Option<()> {
    if snap.entries.len() > FILES_MAX_ENTRIES_PER_DIR {
        return None;
    }
    for entry in &snap.entries {
        validate_entry_name(&entry.name).ok()?;
    }
    for pair in snap.entries.windows(2) {
        if compare_entries(&pair[0], &pair[1]) != Ordering::Less || pair[0].name == pair[1].name {
            return None;
        }
    }
    Some(())
}

fn valid_expanded(expanded: &[String]) -> bool {
    if expanded.len() > FILES_MAX_EXPANDED_DIRS {
        return false;
    }
    for path in expanded {
        if path.is_empty() || validate_rel_path(path).is_err() {
            return false;
        }
    }
    expanded.windows(2).all(|pair| pair[0] < pair[1])
}

fn valid_selected(selected: &str) -> bool {
    selected.is_empty() || validate_rel_path(selected).is_ok()
}

fn valid_dirs_map(dirs: &BTreeMap<String, DirSnapshot>, expanded: &[String]) -> bool {
    if dirs.len() > FILES_MAX_EXPANDED_DIRS + 1 {
        return false;
    }
    dirs.iter().all(|(path, snap)| {
        let allowed = path.is_empty() || expanded.iter().any(|item| item == path);
        allowed && validate_rel_path(path).is_ok() && validate_dir_snapshot(snap).is_some()
    })
}

fn state_from_node(node: &Node) -> Option<FilesState> {
    let Node::Object(object) = node else {
        return None;
    };
    if object.type_name != FILES_TYPE_NAME || object.fields.len() != 4 {
        return None;
    }
    let expanded = extract_expanded(object.fields.get("expanded")?)?;
    let selected = extract_string(object.fields.get("selected")?)?;
    let error = extract_string(object.fields.get("error")?)?;
    let dirs = extract_tree(object.fields.get("tree")?)?;
    let state = FilesState {
        expanded,
        dirs,
        selected,
        error,
    };
    state.is_valid().then_some(state)
}

fn extract_expanded(node: &Node) -> Option<Vec<String>> {
    let Node::List(items) = node else {
        return None;
    };
    items.iter().map(extract_string).collect()
}

fn extract_string(node: &Node) -> Option<String> {
    match node {
        Node::String(text) => Some(text.clone()),
        _ => None,
    }
}

fn extract_tree(node: &Node) -> Option<BTreeMap<String, DirSnapshot>> {
    let Node::Domain(domain) = node else {
        return None;
    };
    if domain.type_name != FILES_TREE_DOMAIN || domain.version != FILES_TREE_VERSION {
        return None;
    }
    decode_dirs_domain(&domain.payload)
}

struct FilesTreeDomain;

impl DomainType for FilesTreeDomain {
    fn type_name(&self) -> &'static str {
        FILES_TREE_DOMAIN
    }

    fn version(&self) -> u32 {
        FILES_TREE_VERSION
    }

    fn validate(&self, payload: &[u8]) -> bool {
        decode_dirs_domain(payload).is_some()
    }

    fn apply_patch(&self, _state: &[u8], _patch: &[u8]) -> Option<Vec<u8>> {
        None
    }
}

struct FilesObjectSchema;

impl ObjectSchema for FilesObjectSchema {
    fn type_name(&self) -> &'static str {
        FILES_TYPE_NAME
    }

    fn fields(&self) -> &'static [(&'static str, FieldType)] {
        &[
            ("error", FieldType::Required(NodeKind::String)),
            ("expanded", FieldType::Required(NodeKind::List)),
            ("selected", FieldType::Required(NodeKind::String)),
            ("tree", FieldType::Required(NodeKind::Domain)),
        ]
    }
}

struct FilesStreamValidator;

impl StreamValidator for FilesStreamValidator {
    fn validate(&self, root: &Node) -> bool {
        state_from_node(root).is_some()
    }
}
