//! Validated schema-v1 snapshots and identifiers of the deterministic harness.

use std::collections::BTreeMap;

use lattice_sync_state::{Node, ObjectNode};
use lattice_workspace::InstanceId;

pub(crate) const IID: &str = "0123456789abcdef0123456789abcdef";

fn object(type_name: &str, fields: &[(&str, Node)]) -> Node {
    Node::Object(ObjectNode {
        type_name: type_name.to_owned(),
        fields: fields
            .iter()
            .map(|(name, node)| ((*name).to_owned(), node.clone()))
            .collect(),
    })
}

/// The one mock instance id.
#[expect(
    clippy::expect_used,
    reason = "IID is a compile-time 32-character lowercase hexadecimal constant, so ID-25 validation is total"
)]
pub(crate) fn instance_id() -> InstanceId {
    InstanceId::new(IID).expect("IID is 32 lowercase hexadecimal characters")
}

/// The harness `/instances` snapshot.
pub(crate) fn directory() -> Node {
    Node::Map(BTreeMap::from([(
        IID.to_owned(),
        object(
            "instance",
            &[
                ("app", Node::string("demo")),
                ("package", Node::string("mock-package")),
                ("mode", Node::string("worker")),
                ("phase", Node::string("running")),
                ("params", Node::string("")),
                (
                    "extension_points",
                    Node::List(vec![
                        Node::string("statusbar"),
                        Node::string("tools"),
                        Node::string("workerpanel"),
                    ]),
                ),
            ],
        ),
    )]))
}

/// The harness `/workspace` snapshot: one session, tab, and placement.
pub(crate) fn workspace() -> Node {
    object(
        "workspace",
        &[(
            "sessions",
            Node::List(vec![object(
                "session",
                &[
                    ("id", Node::string("session-1")),
                    ("title", Node::string("Mock session")),
                    (
                        "tabs",
                        Node::List(vec![object(
                            "tab",
                            &[
                                ("id", Node::string("tab-1")),
                                ("title", Node::string("Demo")),
                                (
                                    "placements",
                                    Node::List(vec![object(
                                        "placement",
                                        &[
                                            ("id", Node::string("placement-1")),
                                            ("instance", Node::string(IID)),
                                            ("surface", Node::string("main")),
                                        ],
                                    )]),
                                ),
                            ],
                        )]),
                    ),
                ],
            )]),
        )],
    )
}
