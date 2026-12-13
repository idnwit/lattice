//! Schema-version-1 whole-tree validators of ID-34 and WSPC-29.
//!
//! Both validators are pure deterministic functions of the complete tree
//! (SP-116). They run on trees that already passed structural validation,
//! so every scan is bounded by the tree bounds (SP-117); they re-check
//! object types, field presence, and primitive kinds self-contained so
//! each is correct as a standalone contract statement, and they never
//! read mutable external state. Neither checks that a placement's
//! instance exists in `/instances` (WSPC-30).

use std::collections::BTreeSet;

use lattice_sync_state::{Node, NodeKind, ObjectNode, StreamValidator};

use crate::bounds::{
    IDIR_MAX_APP_BYTES, IDIR_MAX_EXTENSION_POINTS, IDIR_MAX_INSTANCES, IDIR_MAX_PACKAGE_BYTES,
    IDIR_MAX_PARAMS_BYTES, WSPC_MAX_ID_BYTES, WSPC_MAX_PLACEMENTS, WSPC_MAX_SESSIONS,
    WSPC_MAX_SURFACE_BYTES, WSPC_MAX_TABS, WSPC_MAX_TITLE_BYTES,
};
use crate::id::is_valid_id_encoding;

/// Instance mode vocabulary of `docs/specs/app_sdk/00-instance-modes.md`
/// (IM-1).
pub const INSTANCE_MODES: &[&str] = &["pane", "project", "worker"];

/// Lifecycle phase vocabulary of `docs/specs/app_sdk/03-process.md`.
pub const INSTANCE_PHASES: &[&str] = &["starting", "running", "degraded", "failed", "closing"];

fn string(node: &Node) -> Option<&str> {
    match node {
        Node::String(text) => Some(text),
        _ => None,
    }
}

fn field<'a>(object: &'a ObjectNode, name: &str) -> Option<&'a Node> {
    object.fields.get(name)
}

/// Whether the object has exactly the primitive kind `kind` at `name`.
fn required_kind(object: &ObjectNode, name: &str, kind: NodeKind) -> bool {
    matches!(field(object, name), Some(node) if node.kind() == kind)
}

/// Whether the object carries no field outside `allowed`.
fn only_fields(object: &ObjectNode, allowed: &[&str]) -> bool {
    object
        .fields
        .keys()
        .all(|key| allowed.contains(&key.as_str()))
}

/// The whole-tree validator of the `/instances` family at schema version
/// 1 (ID-34), as a [`StreamValidator`] for registry registration.
pub struct InstanceDirectoryValidatorV1;

impl StreamValidator for InstanceDirectoryValidatorV1 {
    fn validate(&self, root: &Node) -> bool {
        validate_instance_directory_v1(root)
    }
}

/// The whole-tree validator of the `/workspace` family at schema version
/// 1 (WSPC-29), as a [`StreamValidator`] for registry registration.
pub struct WorkspaceValidatorV1;

impl StreamValidator for WorkspaceValidatorV1 {
    fn validate(&self, root: &Node) -> bool {
        validate_workspace_v1(root)
    }
}

/// Schema-version-1 whole-tree validation of the `/instances` stream
/// state (ID-34): root map keyed by valid iid encodings, `instance`
/// record objects with exact fields and primitive kinds, `mode` and
/// `phase` vocabularies, empty `params` in v1, sorted duplicate-free
/// `extension_points`, and every bound of the directory bounds table.
pub fn validate_instance_directory_v1(root: &Node) -> bool {
    let Node::Map(entries) = root else {
        return false;
    };
    if entries.len() > IDIR_MAX_INSTANCES {
        return false;
    }
    entries
        .iter()
        .all(|(iid, record)| is_valid_id_encoding(iid) && valid_instance_record(record))
}

fn valid_instance_record(node: &Node) -> bool {
    let Node::Object(object) = node else {
        return false;
    };
    valid_instance_shape(object) && valid_instance_values(object)
}

fn valid_instance_shape(object: &ObjectNode) -> bool {
    if object.type_name != "instance"
        || !only_fields(
            object,
            &[
                "app",
                "package",
                "mode",
                "project",
                "phase",
                "params",
                "extension_points",
            ],
        )
        || !required_kind(object, "app", NodeKind::String)
        || !required_kind(object, "package", NodeKind::String)
        || !required_kind(object, "mode", NodeKind::String)
        || !required_kind(object, "phase", NodeKind::String)
        || !required_kind(object, "params", NodeKind::String)
        || !required_kind(object, "extension_points", NodeKind::List)
    {
        return false;
    }
    // `project` is the only optional field (ID-23); present means valid.
    match field(object, "project") {
        Some(project) => matches!(project, Node::String(text) if is_valid_id_encoding(text)),
        None => true,
    }
}

fn valid_instance_values(object: &ObjectNode) -> bool {
    let valid_strings = [
        ("app", IDIR_MAX_APP_BYTES),
        ("package", IDIR_MAX_PACKAGE_BYTES),
        ("params", IDIR_MAX_PARAMS_BYTES),
    ]
    .into_iter()
    .all(
        |(name, max)| matches!(field(object, name), Some(Node::String(text)) if text.len() <= max),
    );
    if !valid_strings {
        return false;
    }
    let mode = field(object, "mode").and_then(string);
    let phase = field(object, "phase").and_then(string);
    let params = field(object, "params").and_then(string);
    let (Some(mode), Some(phase), Some(params)) = (mode, phase, params) else {
        return false;
    };
    if !INSTANCE_MODES.contains(&mode) || !INSTANCE_PHASES.contains(&phase) {
        return false;
    }
    // ID-30: in schema version 1 `params` is always the empty string.
    if !params.is_empty() {
        return false;
    }
    let Some(Node::List(points)) = field(object, "extension_points") else {
        return false;
    };
    if points.len() > IDIR_MAX_EXTENSION_POINTS {
        return false;
    }
    let mut names: Vec<&str> = Vec::with_capacity(points.len());
    for point in points {
        let Some(name) = string(point) else {
            return false;
        };
        names.push(name);
    }
    // Sorted and duplicate-free exactly: strictly increasing order.
    names.windows(2).all(|pair| pair[0] < pair[1])
}

/// Schema-version-1 whole-tree validation of the `/workspace` stream
/// state (WSPC-29): root object `workspace`, exact object types and
/// fields at every schema position, ids unique within their record type
/// across the workspace, `(tab, instance)` attachments unique across the
/// workspace, `instance` a valid iid encoding, `surface` exactly `main`,
/// and every bound of the workspace bounds table.
pub fn validate_workspace_v1(root: &Node) -> bool {
    let Node::Object(workspace) = root else {
        return false;
    };
    if workspace.type_name != "workspace"
        || !only_fields(workspace, &["sessions"])
        || !required_kind(workspace, "sessions", NodeKind::List)
    {
        return false;
    }
    let Some(Node::List(sessions)) = field(workspace, "sessions") else {
        return false;
    };
    if sessions.len() > WSPC_MAX_SESSIONS {
        return false;
    }
    let mut session_ids = BTreeSet::new();
    let mut tab_ids = BTreeSet::new();
    let mut placement_ids = BTreeSet::new();
    let mut attachments = BTreeSet::new();
    for session in sessions {
        if !valid_session(session, &mut tab_ids, &mut placement_ids, &mut attachments) {
            return false;
        }
        let Some(id) = record_id(session) else {
            return false;
        };
        if !session_ids.insert(id.to_owned()) {
            return false;
        }
    }
    true
}

fn node_field<'a>(node: &'a Node, name: &str) -> Option<&'a Node> {
    let Node::Object(object) = node else {
        return None;
    };
    field(object, name)
}

fn record_id(object_node: &Node) -> Option<&str> {
    node_field(object_node, "id").and_then(string)
}

/// Whether `id` is within the id byte bound; uniqueness across the
/// workspace is enforced by the caller's per-record-type set.
fn valid_id(id: &str) -> bool {
    id.len() <= WSPC_MAX_ID_BYTES
}

fn valid_title(object: &ObjectNode) -> bool {
    matches!(field(object, "title"), Some(Node::String(title)) if title.len() <= WSPC_MAX_TITLE_BYTES)
}

fn valid_session(
    node: &Node,
    tab_ids: &mut BTreeSet<String>,
    placement_ids: &mut BTreeSet<String>,
    attachments: &mut BTreeSet<(String, String)>,
) -> bool {
    let Node::Object(object) = node else {
        return false;
    };
    if object.type_name != "session"
        || !only_fields(object, &["id", "project", "title", "tabs"])
        || !required_kind(object, "id", NodeKind::String)
        || !required_kind(object, "project", NodeKind::String)
        || !required_kind(object, "title", NodeKind::String)
        || !required_kind(object, "tabs", NodeKind::List)
        || !valid_title(object)
        || !matches!(field(object, "id").and_then(string), Some(id) if valid_id(id))
        // WSPC-29 `project` row: encoding only, never existence (WSPC-38).
        || !field(object, "project")
            .and_then(string)
            .is_some_and(is_valid_id_encoding)
    {
        return false;
    }
    let Some(Node::List(tabs)) = field(object, "tabs") else {
        return false;
    };
    if tabs.len() > WSPC_MAX_TABS {
        return false;
    }
    for tab in tabs {
        if !valid_tab(tab, placement_ids, attachments) {
            return false;
        }
        let Some(id) = record_id(tab) else {
            return false;
        };
        if !tab_ids.insert(id.to_owned()) {
            return false;
        }
    }
    true
}

fn valid_tab(
    node: &Node,
    placement_ids: &mut BTreeSet<String>,
    attachments: &mut BTreeSet<(String, String)>,
) -> bool {
    let Node::Object(object) = node else {
        return false;
    };
    if object.type_name != "tab"
        || !only_fields(object, &["id", "title", "placements"])
        || !required_kind(object, "id", NodeKind::String)
        || !required_kind(object, "title", NodeKind::String)
        || !required_kind(object, "placements", NodeKind::List)
        || !valid_title(object)
        || !matches!(field(object, "id").and_then(string), Some(id) if valid_id(id))
    {
        return false;
    }
    let Some(Node::List(placements)) = field(object, "placements") else {
        return false;
    };
    if placements.len() > WSPC_MAX_PLACEMENTS {
        return false;
    }
    let Some(tab_id) = field(object, "id").and_then(string) else {
        return false;
    };
    valid_placements(placements, tab_id, placement_ids, attachments)
}

fn valid_placements(
    placements: &[Node],
    tab_id: &str,
    placement_ids: &mut BTreeSet<String>,
    attachments: &mut BTreeSet<(String, String)>,
) -> bool {
    placements.iter().all(|placement| {
        valid_placement(placement)
            && record_id(placement).is_some_and(|id| placement_ids.insert(id.to_owned()))
            && node_field(placement, "instance")
                .and_then(string)
                .is_some_and(|instance| {
                    attachments.insert((tab_id.to_owned(), instance.to_owned()))
                })
    })
}

fn valid_placement(node: &Node) -> bool {
    let Node::Object(object) = node else {
        return false;
    };
    if object.type_name != "placement"
        || !only_fields(object, &["id", "instance", "surface"])
        || !required_kind(object, "id", NodeKind::String)
        || !required_kind(object, "instance", NodeKind::String)
        || !required_kind(object, "surface", NodeKind::String)
        || !matches!(field(object, "id").and_then(string), Some(id) if valid_id(id))
    {
        return false;
    }
    let instance = field(object, "instance").and_then(string);
    let surface = field(object, "surface").and_then(string);
    let (Some(instance), Some(surface)) = (instance, surface) else {
        return false;
    };
    if instance.len() > WSPC_MAX_ID_BYTES || !is_valid_id_encoding(instance) {
        return false;
    }
    // WSPC-7: `surface` is `main` in the first slice.
    surface.len() <= WSPC_MAX_SURFACE_BYTES && surface == "main"
}
