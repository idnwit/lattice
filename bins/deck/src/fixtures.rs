//! Fixture `/workspace` of the deck: one placement of the demo instance.
//!
//! Temporary (R4 spec-gap decision 4): the deck owns no workspace replica
//! yet, so it ingests this snapshot itself. `/instances` and the instance
//! state are synced from the worker for real.

use lattice_app_host::scoped_iid;
use lattice_app_package::InstanceMode;
use lattice_demo_package::APP_ID;
use lattice_sync_state::{Node, ObjectNode};
use lattice_workspace::InstanceId;

/// The demo's worker-mode singleton `iid` (ID-36).
pub(crate) fn demo_iid() -> InstanceId {
    scoped_iid(InstanceMode::Worker, APP_ID, None)
}

/// The project every fixture session belongs to (WSPC-36).
const FIXTURE_PROJECT: &str = "5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a";
fn object(type_name: &str, fields: &[(&str, Node)]) -> Node {
    Node::Object(ObjectNode {
        type_name: type_name.to_owned(),
        fields: fields
            .iter()
            .map(|(name, node)| ((*name).to_owned(), node.clone()))
            .collect(),
    })
}

/// The schema-v1 `/workspace` snapshot: one session, tab, and placement.
pub(crate) fn workspace() -> Node {
    let placement = object(
        "placement",
        &[
            ("id", Node::string("placement-1")),
            ("instance", Node::string(demo_iid().as_str())),
            ("surface", Node::string("main")),
        ],
    );
    let tab = object(
        "tab",
        &[
            ("id", Node::string("tab-1")),
            ("title", Node::string("Demo")),
            ("placements", Node::List(vec![placement])),
        ],
    );
    let session = object(
        "session",
        &[
            ("id", Node::string("session-1")),
            ("project", Node::string(FIXTURE_PROJECT)),
            ("title", Node::string("Demo session")),
            ("tabs", Node::List(vec![tab])),
        ],
    );
    object("workspace", &[("sessions", Node::List(vec![session]))])
}
