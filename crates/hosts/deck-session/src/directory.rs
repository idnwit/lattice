//! Facts the session needs from one validated `/instances` snapshot.

use std::collections::BTreeMap;

use lattice_sync_state::Node;
use lattice_workspace::InstanceId;

/// One directory record as the session sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    /// Application id (`app`).
    pub(crate) app: String,
    /// Selected package identifier (`package`), parsed at viewer selection.
    pub(crate) package: String,
    /// Phase `running` or `degraded` (ID-14, WH-20).
    pub(crate) live: bool,
}

/// Entries of a snapshot the replica already validated with
/// `instances_registry_v1`; anything unexpected is skipped.
pub(crate) fn entries(root: &Node) -> BTreeMap<InstanceId, Entry> {
    let Node::Map(records) = root else {
        return BTreeMap::new();
    };
    records
        .iter()
        .filter_map(|(key, record)| {
            let iid = InstanceId::new(key)?;
            let Node::Object(object) = record else {
                return None;
            };
            let app = match object.fields.get("app") {
                Some(Node::String(app)) => app.clone(),
                _ => return None,
            };
            let package = match object.fields.get("package") {
                Some(Node::String(package)) => package.clone(),
                _ => return None,
            };
            let live = matches!(
                object.fields.get("phase"),
                Some(Node::String(phase)) if phase == "running" || phase == "degraded"
            );
            Some((iid, Entry { app, package, live }))
        })
        .collect()
}
