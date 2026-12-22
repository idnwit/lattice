use std::collections::BTreeMap;

use lattice_sync_state::{
    FieldType, Node, NodeKind, ObjectNode, ObjectSchema, StreamValidator, validate_tree,
};

use crate::{
    ID_LEN, INSTANCE_PHASES, InstanceId, PlacementAttachRequest, PlacementAttachResponse,
    PlacementDetachRequest, PlacementDetachResponse, RpcCodecError, SessionCreateRequest,
    SessionCreateResponse, SessionKillRequest, SessionKillResponse, SessionRenameRequest,
    SessionRenameResponse, TabCloseRequest, TabCloseResponse, TabCreateRequest, TabCreateResponse,
    TabRenameRequest, TabRenameResponse, WorkspaceError, decode_canonical, encode_canonical,
    instance_state_stream_name, is_valid_id_encoding, validate_instance_directory_v1,
    validate_workspace_v1,
};
use crate::{INSTANCES_STREAM, WORKSPACE_STREAM, instances_registry_v1, workspace_registry_v1};

const IID_A: &str = "0123456789abcdef0123456789abcdef";
const IID_B: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const PROJECT: &str = "5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a";

fn object(type_name: &str, fields: &[(&str, Node)]) -> Node {
    Node::Object(ObjectNode {
        type_name: type_name.to_owned(),
        fields: fields
            .iter()
            .map(|(name, node)| ((*name).to_owned(), node.clone()))
            .collect(),
    })
}

fn instance_record() -> Node {
    object(
        "instance",
        &[
            ("app", Node::string("terminal")),
            ("package", Node::string("pkg")),
            ("mode", Node::string("pane")),
            ("phase", Node::string("running")),
            ("params", Node::string("")),
            (
                "extension_points",
                Node::List(vec![Node::string("a"), Node::string("b")]),
            ),
        ],
    )
}

fn directory(record: Node) -> Node {
    Node::Map(BTreeMap::from([(IID_A.to_owned(), record)]))
}

fn placement(id: &str, instance: &str, surface: &str) -> Node {
    object(
        "placement",
        &[
            ("id", Node::string(id)),
            ("instance", Node::string(instance)),
            ("surface", Node::string(surface)),
        ],
    )
}

fn tab(id: &str, placements: Vec<Node>) -> Node {
    object(
        "tab",
        &[
            ("id", Node::string(id)),
            ("title", Node::string("")),
            ("placements", Node::List(placements)),
        ],
    )
}

fn session(id: &str, tabs: Vec<Node>) -> Node {
    session_in(id, PROJECT, tabs)
}

fn session_in(id: &str, project: &str, tabs: Vec<Node>) -> Node {
    object(
        "session",
        &[
            ("id", Node::string(id)),
            ("project", Node::string(project)),
            ("title", Node::string("")),
            ("tabs", Node::List(tabs)),
        ],
    )
}

fn workspace(sessions: Vec<Node>) -> Node {
    object("workspace", &[("sessions", Node::List(sessions))])
}

fn valid_workspace() -> Node {
    workspace(vec![session(
        "s1",
        vec![tab("t1", vec![placement("p1", IID_A, "main")])],
    )])
}

// --- id encoding (ID-25) ---

#[test]
fn id_encoding_accepts_exactly_32_lowercase_hex() {
    assert!(is_valid_id_encoding(IID_A));
    assert!(is_valid_id_encoding(&"f".repeat(ID_LEN)));
    assert!(is_valid_id_encoding(&"0".repeat(ID_LEN)));
}

#[test]
fn id_encoding_rejects_everything_else() {
    assert!(!is_valid_id_encoding(""));
    assert!(!is_valid_id_encoding(&"a".repeat(31)));
    assert!(!is_valid_id_encoding(&"a".repeat(33)));
    assert!(!is_valid_id_encoding(&"A".repeat(32)));
    assert!(!is_valid_id_encoding(&"g".repeat(32)));
    assert!(!is_valid_id_encoding("0123456789abcdef0123456789abcde_-"));
}

#[test]
fn instance_id_wraps_only_valid_encodings() {
    assert!(InstanceId::new(IID_A).is_some());
    assert!(InstanceId::new("nope").is_none());
    let id = InstanceId::new(IID_A).expect("valid constant iid");
    assert_eq!(id.as_str(), IID_A);
    assert_eq!(id.to_string(), IID_A);
}

// --- stream names (ID-1, ID-19, WSPC-1) ---

#[test]
fn stream_names_are_exact() {
    assert_eq!(INSTANCES_STREAM, "/instances");
    assert_eq!(WORKSPACE_STREAM, "/workspace");
    let id = InstanceId::new(IID_A).expect("valid constant iid");
    assert_eq!(
        instance_state_stream_name(&id),
        format!("/instances/{IID_A}/state")
    );
}

#[test]
fn stream_names_satisfy_sync_segment_rules() {
    let id = InstanceId::new(IID_A).expect("valid constant iid");
    for name in [
        INSTANCES_STREAM.to_owned(),
        WORKSPACE_STREAM.to_owned(),
        instance_state_stream_name(&id),
    ] {
        assert!(name.len() <= 256);
        assert!(name.starts_with('/'));
        assert!(!name.ends_with('/'));
        for segment in name[1..].split('/') {
            assert!(!segment.is_empty());
            assert!(
                segment.bytes().all(|b| b.is_ascii_lowercase()
                    || b.is_ascii_digit()
                    || b == b'-'
                    || b == b'_')
            );
            assert!(
                segment
                    .bytes()
                    .next()
                    .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            );
        }
    }
}

// --- RPC golden bytes (WSR-2, WSR-3, WSR-7) ---

#[test]
fn workspace_error_variant_indices_have_golden_bytes() {
    let variants = [
        WorkspaceError::UnknownSession,
        WorkspaceError::UnknownTab,
        WorkspaceError::UnknownPlacement,
        WorkspaceError::UnknownInstance,
        WorkspaceError::InstanceClosing,
        WorkspaceError::IncompatibleSurface,
        WorkspaceError::DuplicateAttachment,
        WorkspaceError::BoundsExceeded,
        WorkspaceError::UnknownProject,
        WorkspaceError::ProjectMismatch,
    ];
    for (index, error) in variants.into_iter().enumerate() {
        assert_eq!(encode_canonical(&error), [index as u8], "index={index}");
    }
}

#[test]
fn request_records_encode_fields_in_table_order() {
    assert_eq!(
        encode_canonical(&SessionCreateRequest {
            project: "p".to_owned(),
            title: "hi".to_owned()
        }),
        [1, 112, 2, 104, 105]
    );
    assert_eq!(
        encode_canonical(&SessionRenameRequest {
            session: "s".to_owned(),
            title: "n".to_owned()
        }),
        [1, 115, 1, 110]
    );
    assert_eq!(
        encode_canonical(&SessionKillRequest {
            session: "s".to_owned()
        }),
        [1, 115]
    );
    assert_eq!(
        encode_canonical(&TabCreateRequest {
            session: "s".to_owned(),
            title: "t".to_owned()
        }),
        [1, 115, 1, 116]
    );
    assert_eq!(
        encode_canonical(&TabRenameRequest {
            tab: "t".to_owned(),
            title: "n".to_owned()
        }),
        [1, 116, 1, 110]
    );
    assert_eq!(
        encode_canonical(&TabCloseRequest {
            tab: "t".to_owned()
        }),
        [1, 116]
    );
    assert_eq!(
        encode_canonical(&PlacementAttachRequest {
            tab: "t".to_owned(),
            instance: "i".to_owned()
        }),
        [1, 116, 1, 105]
    );
    assert_eq!(
        encode_canonical(&PlacementDetachRequest {
            placement: "p".to_owned()
        }),
        [1, 112]
    );
}

#[test]
fn response_enums_have_golden_bytes() {
    assert_eq!(
        encode_canonical(&SessionCreateResponse::Ok("s1".to_owned())),
        [0, 2, 115, 49]
    );
    assert_eq!(
        encode_canonical(&SessionCreateResponse::Error(
            WorkspaceError::UnknownInstance
        )),
        [1, 3]
    );
    assert_eq!(
        encode_canonical(&TabCreateResponse::Ok("t1".to_owned())),
        [0, 2, 116, 49]
    );
    assert_eq!(
        encode_canonical(&TabCreateResponse::Error(WorkspaceError::UnknownSession)),
        [1, 0]
    );
    assert_eq!(
        encode_canonical(&PlacementAttachResponse::Ok("p1".to_owned())),
        [0, 2, 112, 49]
    );
    assert_eq!(
        encode_canonical(&PlacementAttachResponse::Error(
            WorkspaceError::DuplicateAttachment
        )),
        [1, 6]
    );
    // Unit ok responses have no bytes after the variant tag.
    assert_eq!(encode_canonical(&SessionRenameResponse::Ok), [0]);
    assert_eq!(
        encode_canonical(&SessionRenameResponse::Error(
            WorkspaceError::UnknownSession
        )),
        [1, 0]
    );
    assert_eq!(encode_canonical(&SessionKillResponse::Ok), [0]);
    assert_eq!(
        encode_canonical(&SessionKillResponse::Error(WorkspaceError::UnknownSession)),
        [1, 0]
    );
    assert_eq!(encode_canonical(&TabRenameResponse::Ok), [0]);
    assert_eq!(
        encode_canonical(&TabRenameResponse::Error(WorkspaceError::UnknownTab)),
        [1, 1]
    );
    assert_eq!(encode_canonical(&TabCloseResponse::Ok), [0]);
    assert_eq!(
        encode_canonical(&TabCloseResponse::Error(WorkspaceError::UnknownTab)),
        [1, 1]
    );
    // Detach ok is unit: no bytes after the variant tag.
    assert_eq!(encode_canonical(&PlacementDetachResponse::Ok), [0]);
    assert_eq!(
        encode_canonical(&PlacementDetachResponse::Error(
            WorkspaceError::UnknownPlacement
        )),
        [1, 2]
    );
}

#[test]
fn method_names_are_exact() {
    assert_eq!(crate::METHOD_SESSION_CREATE, "workspace.session.create");
    assert_eq!(crate::METHOD_SESSION_RENAME, "workspace.session.rename");
    assert_eq!(crate::METHOD_SESSION_KILL, "workspace.session.kill");
    assert_eq!(crate::METHOD_TAB_CREATE, "workspace.tab.create");
    assert_eq!(crate::METHOD_TAB_RENAME, "workspace.tab.rename");
    assert_eq!(crate::METHOD_TAB_CLOSE, "workspace.tab.close");
    assert_eq!(crate::METHOD_PLACEMENT_ATTACH, "workspace.placement.attach");
    assert_eq!(crate::METHOD_PLACEMENT_DETACH, "workspace.placement.detach");
}

// --- RPC canonical codec ---

#[test]
fn every_payload_roundtrips_canonically() {
    fn roundtrip<T>(value: T)
    where
        T: serde::Serialize + for<'de> serde::Deserialize<'de> + PartialEq + std::fmt::Debug,
    {
        let bytes = encode_canonical(&value);
        assert_eq!(decode_canonical::<T>(&bytes), Ok(value));
    }

    roundtrip(SessionCreateRequest {
        project: PROJECT.to_owned(),
        title: "session".to_owned(),
    });
    roundtrip(SessionRenameRequest {
        session: "s".to_owned(),
        title: "renamed".to_owned(),
    });
    roundtrip(SessionKillRequest {
        session: "s".to_owned(),
    });
    roundtrip(TabCreateRequest {
        session: "s".to_owned(),
        title: "tab".to_owned(),
    });
    roundtrip(TabRenameRequest {
        tab: "t".to_owned(),
        title: "renamed".to_owned(),
    });
    roundtrip(TabCloseRequest {
        tab: "t".to_owned(),
    });
    roundtrip(PlacementAttachRequest {
        tab: "t".to_owned(),
        instance: IID_A.to_owned(),
    });
    roundtrip(PlacementDetachRequest {
        placement: "p".to_owned(),
    });
    roundtrip(SessionCreateResponse::Ok("s".to_owned()));
    roundtrip(SessionCreateResponse::Error(WorkspaceError::BoundsExceeded));
    roundtrip(SessionCreateResponse::Error(WorkspaceError::UnknownProject));
    roundtrip(PlacementAttachResponse::Error(
        WorkspaceError::ProjectMismatch,
    ));
    roundtrip(TabCreateResponse::Ok("t".to_owned()));
    roundtrip(TabCreateResponse::Error(WorkspaceError::UnknownSession));
    roundtrip(PlacementAttachResponse::Ok("p".to_owned()));
    roundtrip(PlacementAttachResponse::Error(
        WorkspaceError::DuplicateAttachment,
    ));
    roundtrip(PlacementDetachResponse::Ok);
    roundtrip(PlacementDetachResponse::Error(
        WorkspaceError::UnknownPlacement,
    ));
    roundtrip(SessionRenameResponse::Ok);
    roundtrip(SessionRenameResponse::Error(WorkspaceError::BoundsExceeded));
    roundtrip(SessionKillResponse::Ok);
    roundtrip(SessionKillResponse::Error(WorkspaceError::UnknownSession));
    roundtrip(TabRenameResponse::Ok);
    roundtrip(TabRenameResponse::Error(WorkspaceError::BoundsExceeded));
    roundtrip(TabCloseResponse::Ok);
    roundtrip(TabCloseResponse::Error(WorkspaceError::UnknownTab));
}

#[test]
fn decode_rejects_malformed_trailing_and_noncanonical_bytes() {
    assert_eq!(RpcCodecError::Decode.code(), "workspace_rpc.decode");
    let bytes = encode_canonical(&PlacementDetachResponse::Ok);
    // Truncated.
    assert_eq!(
        decode_canonical::<PlacementDetachResponse>(&[]),
        Err(RpcCodecError::Decode)
    );
    // Trailing bytes.
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert_eq!(
        decode_canonical::<PlacementDetachResponse>(&trailing),
        Err(RpcCodecError::Decode)
    );
    // Unknown variant index.
    assert_eq!(
        decode_canonical::<PlacementDetachResponse>(&[2]),
        Err(RpcCodecError::Decode)
    );
    // Non-minimal varint encoding of variant 0.
    assert_eq!(
        decode_canonical::<PlacementDetachResponse>(&[0x80, 0x00]),
        Err(RpcCodecError::Decode)
    );
    // Non-canonical string length varint in a request record.
    assert_eq!(
        decode_canonical::<PlacementDetachRequest>(&[0x81, 0x00, 112]),
        Err(RpcCodecError::Decode)
    );
}

// --- directory validator (ID-34) ---

#[test]
fn valid_directory_passes() {
    assert!(validate_instance_directory_v1(&Node::Map(BTreeMap::new())));
    assert!(validate_instance_directory_v1(
        &directory(instance_record())
    ));
    let mut record_fields = match directory(instance_record()) {
        Node::Map(map) => map,
        _ => unreachable!(),
    };
    let entry = record_fields.get_mut(IID_A).expect("valid constant iid");
    if let Node::Object(object) = entry {
        object
            .fields
            .insert("project".to_owned(), Node::string(IID_B));
    }
    assert!(validate_instance_directory_v1(&Node::Map(record_fields)));
}

fn reject_directory(record: Node) {
    assert!(!validate_instance_directory_v1(&directory(record)));
}

#[test]
fn directory_rejects_non_map_root() {
    assert!(!validate_instance_directory_v1(&Node::Null));
    assert!(!validate_instance_directory_v1(&instance_record()));
}

#[test]
fn directory_rejects_invalid_key_encodings() {
    for key in ["", "abc", &"A".repeat(32), &"g".repeat(32)] {
        let map = BTreeMap::from([(key.to_owned(), instance_record())]);
        assert!(
            !validate_instance_directory_v1(&Node::Map(map)),
            "key={key}"
        );
    }
}

#[test]
fn directory_rejects_wrong_value_shape() {
    reject_directory(Node::string("x"));
    reject_directory(object("other", &[]));
    // Missing required field.
    reject_directory(object("instance", &[("app", Node::string("terminal"))]));
    // Unknown extra field.
    reject_directory(object(
        "instance",
        &[
            ("app", Node::string("terminal")),
            ("package", Node::string("pkg")),
            ("mode", Node::string("pane")),
            ("phase", Node::string("running")),
            ("params", Node::string("")),
            ("extension_points", Node::List(vec![])),
            ("extra", Node::string("x")),
        ],
    ));
    // Wrong primitive kind.
    reject_directory(object(
        "instance",
        &[
            ("app", Node::List(vec![])),
            ("package", Node::string("pkg")),
            ("mode", Node::string("pane")),
            ("phase", Node::string("running")),
            ("params", Node::string("")),
            ("extension_points", Node::List(vec![])),
        ],
    ));
}

fn mutate_instance_field(name: &str, value: Node) -> Node {
    let Node::Object(mut object) = instance_record() else {
        unreachable!()
    };
    object.fields.insert(name.to_owned(), value);
    Node::Object(object)
}

#[test]
fn directory_rejects_invalid_project_encoding() {
    reject_directory(mutate_instance_field("project", Node::string("bad")));
    reject_directory(mutate_instance_field("project", Node::List(vec![])));
}

#[test]
fn directory_rejects_unknown_mode_and_phase() {
    reject_directory(mutate_instance_field("mode", Node::string("global")));
    reject_directory(mutate_instance_field("mode", Node::string("")));
    reject_directory(mutate_instance_field("phase", Node::string("zombie")));
    for mode in ["pane", "project", "worker"] {
        assert!(validate_instance_directory_v1(&directory(
            mutate_instance_field("mode", Node::string(mode))
        )));
    }
    for phase in INSTANCE_PHASES {
        assert!(validate_instance_directory_v1(&directory(
            mutate_instance_field("phase", Node::string(phase))
        )));
    }
}

#[test]
fn directory_rejects_non_empty_params_in_v1() {
    reject_directory(mutate_instance_field("params", Node::string("x")));
}

#[test]
fn directory_enforces_extension_point_ordering() {
    let points = |names: &[&str]| {
        mutate_instance_field(
            "extension_points",
            Node::List(names.iter().map(|n| Node::string(n)).collect()),
        )
    };
    assert!(validate_instance_directory_v1(&directory(points(&[]))));
    assert!(validate_instance_directory_v1(&directory(points(&["a"]))));
    assert!(validate_instance_directory_v1(&directory(points(&[
        "a", "b"
    ]))));
    // Unsorted.
    reject_directory(points(&["b", "a"]));
    // Duplicates.
    reject_directory(points(&["a", "a"]));
    // Non-string element.
    reject_directory(mutate_instance_field(
        "extension_points",
        Node::List(vec![Node::Null]),
    ));
}

#[test]
fn directory_enforces_bounds() {
    let over = crate::IDIR_MAX_APP_BYTES + 1;
    reject_directory(mutate_instance_field(
        "app",
        Node::string(&"a".repeat(over)),
    ));
    let over = crate::IDIR_MAX_PACKAGE_BYTES + 1;
    reject_directory(mutate_instance_field(
        "package",
        Node::string(&"p".repeat(over)),
    ));
    let over = crate::IDIR_MAX_PARAMS_BYTES + 1;
    reject_directory(mutate_instance_field(
        "params",
        Node::string(&"p".repeat(over)),
    ));
    let points: Vec<Node> = (0..=crate::IDIR_MAX_EXTENSION_POINTS)
        .map(|i| Node::string(&format!("p{i:03}")))
        .collect();
    reject_directory(mutate_instance_field(
        "extension_points",
        Node::List(points),
    ));
    let map: BTreeMap<String, Node> = (0..=crate::IDIR_MAX_INSTANCES)
        .map(|i| (format!("{i:032x}"), instance_record()))
        .collect();
    assert!(!validate_instance_directory_v1(&Node::Map(map)));
}

// --- workspace validator (WSPC-29) ---

#[test]
fn valid_workspace_passes() {
    assert!(validate_workspace_v1(&valid_workspace()));
    // Empty workspace and empty sessions are valid (WSPC-18).
    assert!(validate_workspace_v1(&workspace(vec![])));
    assert!(validate_workspace_v1(&workspace(vec![session(
        "s",
        vec![]
    )])));
}

#[test]
fn workspace_rejects_wrong_root() {
    assert!(!validate_workspace_v1(&Node::Null));
    assert!(!validate_workspace_v1(&Node::Map(BTreeMap::new())));
    assert!(!validate_workspace_v1(&object("other", &[])));
    // Missing sessions field.
    assert!(!validate_workspace_v1(&object("workspace", &[])));
    // Unknown extra field.
    assert!(!validate_workspace_v1(&object(
        "workspace",
        &[
            ("sessions", Node::List(vec![])),
            ("extra", Node::string("x")),
        ],
    )));
    // Wrong primitive kind.
    assert!(!validate_workspace_v1(&object(
        "workspace",
        &[("sessions", Node::string("x"))],
    )));
}

#[test]
fn workspace_rejects_wrong_element_types() {
    assert!(!validate_workspace_v1(&workspace(vec![Node::Null])));
    assert!(!validate_workspace_v1(&workspace(vec![object("tab", &[])])));
    assert!(!validate_workspace_v1(&workspace(vec![session(
        "s",
        vec![Node::Null],
    )])));
    assert!(!validate_workspace_v1(&workspace(vec![session(
        "s",
        vec![tab("t", vec![Node::Null])],
    )])));
    // Misplaced object types at schema positions.
    assert!(!validate_workspace_v1(&workspace(vec![session(
        "s",
        vec![session("t", vec![])],
    )])));
}

#[test]
fn workspace_rejects_missing_and_extra_fields() {
    let broken_session = object(
        "session",
        &[
            ("id", Node::string("s")),
            ("project", Node::string(PROJECT)),
            ("title", Node::string("")),
        ],
    );
    assert!(!validate_workspace_v1(&workspace(vec![broken_session])));
    // WSPC-20, WSPC-36: `project` is required.
    let no_project = object(
        "session",
        &[
            ("id", Node::string("s")),
            ("title", Node::string("")),
            ("tabs", Node::List(vec![])),
        ],
    );
    assert!(!validate_workspace_v1(&workspace(vec![no_project])));
    let extra_session = object(
        "session",
        &[
            ("id", Node::string("s")),
            ("project", Node::string(PROJECT)),
            ("title", Node::string("")),
            ("tabs", Node::List(vec![])),
            ("extra", Node::Null),
        ],
    );
    assert!(!validate_workspace_v1(&workspace(vec![extra_session])));
    let wrong_kind = object(
        "tab",
        &[
            ("id", Node::string("t")),
            ("title", Node::string("")),
            ("placements", Node::Map(BTreeMap::new())),
        ],
    );
    assert!(!validate_workspace_v1(&workspace(vec![session(
        "s",
        vec![wrong_kind],
    )])));
}

#[test]
fn workspace_enforces_instance_encoding_and_surface() {
    let bad_instance = workspace(vec![session(
        "s",
        vec![tab("t", vec![placement("p", "not-an-iid", "main")])],
    )]);
    assert!(!validate_workspace_v1(&bad_instance));
    let uppercase = workspace(vec![session(
        "s",
        vec![tab("t", vec![placement("p", &"A".repeat(32), "main")])],
    )]);
    assert!(!validate_workspace_v1(&uppercase));
    for surface in ["side", "", "Main"] {
        let tree = workspace(vec![session(
            "s",
            vec![tab("t", vec![placement("p", IID_A, surface)])],
        )]);
        assert!(!validate_workspace_v1(&tree), "surface={surface}");
    }
}

// WSPC-29 `project` row: a valid ID-25 encoding, never an existence check
// (WSPC-38).
#[test]
fn workspace_enforces_project_encoding() {
    let wrong_kind = object(
        "session",
        &[
            ("id", Node::string("s")),
            ("project", Node::List(vec![])),
            ("title", Node::string("")),
            ("tabs", Node::List(vec![])),
        ],
    );
    assert!(!validate_workspace_v1(&workspace(vec![wrong_kind])));
    for project in ["", "not-a-project", &"A".repeat(32), &"a".repeat(33)] {
        let tree = workspace(vec![session_in("s", project, vec![])]);
        assert!(!validate_workspace_v1(&tree), "project={project}");
    }
    // Two sessions may share one project; any valid encoding passes.
    let tree = workspace(vec![
        session_in("s1", IID_B, vec![]),
        session_in("s2", IID_B, vec![]),
    ]);
    assert!(validate_workspace_v1(&tree));
}

#[test]
fn workspace_enforces_id_uniqueness_within_record_type() {
    // Duplicate session ids.
    let tree = workspace(vec![session("s", vec![]), session("s", vec![])]);
    assert!(!validate_workspace_v1(&tree));
    // Duplicate tab ids across different sessions.
    let tree = workspace(vec![
        session("s1", vec![tab("t", vec![])]),
        session("s2", vec![tab("t", vec![])]),
    ]);
    assert!(!validate_workspace_v1(&tree));
    // Duplicate placement ids across different tabs.
    let tree = workspace(vec![session(
        "s",
        vec![
            tab("t1", vec![placement("p", IID_A, "main")]),
            tab("t2", vec![placement("p", IID_B, "main")]),
        ],
    )]);
    assert!(!validate_workspace_v1(&tree));
    // Same value in different record types is fine.
    let tree = workspace(vec![session(
        "x",
        vec![tab("x", vec![placement("x", IID_A, "main")])],
    )]);
    assert!(validate_workspace_v1(&tree));
    // Distinct ids everywhere pass.
    let tree = workspace(vec![
        session("s1", vec![tab("t1", vec![placement("p1", IID_A, "main")])]),
        session("s2", vec![tab("t2", vec![placement("p2", IID_B, "main")])]),
    ]);
    assert!(validate_workspace_v1(&tree));
}

#[test]
fn workspace_enforces_attachment_uniqueness_per_tab() {
    // The same instance twice in one tab is a duplicate attachment.
    let tree = workspace(vec![session(
        "s",
        vec![tab(
            "t",
            vec![
                placement("p1", IID_A, "main"),
                placement("p2", IID_A, "main"),
            ],
        )],
    )]);
    assert!(!validate_workspace_v1(&tree));
    // The same instance in different tabs is a different `(tab, instance)`
    // pair and remains valid state in schema version 1.
    let tree = workspace(vec![session(
        "s",
        vec![
            tab("t1", vec![placement("p1", IID_A, "main")]),
            tab("t2", vec![placement("p2", IID_A, "main")]),
        ],
    )]);
    assert!(validate_workspace_v1(&tree));
}

#[test]
fn workspace_enforces_bounds() {
    let over_id = "i".repeat(crate::WSPC_MAX_ID_BYTES + 1);
    let tree = workspace(vec![session(&over_id, vec![])]);
    assert!(!validate_workspace_v1(&tree));
    let over_title = object(
        "session",
        &[
            ("id", Node::string("s")),
            ("project", Node::string(PROJECT)),
            (
                "title",
                Node::string(&"t".repeat(crate::WSPC_MAX_TITLE_BYTES + 1)),
            ),
            ("tabs", Node::List(vec![])),
        ],
    );
    assert!(!validate_workspace_v1(&workspace(vec![over_title])));
    let sessions: Vec<Node> = (0..=crate::WSPC_MAX_SESSIONS)
        .map(|i| session(&format!("s{i}"), vec![]))
        .collect();
    assert!(!validate_workspace_v1(&workspace(sessions)));
    let tabs: Vec<Node> = (0..=crate::WSPC_MAX_TABS)
        .map(|i| tab(&format!("t{i}"), vec![]))
        .collect();
    assert!(!validate_workspace_v1(&workspace(vec![session("s", tabs)])));
    let bad_surface = placement("p", IID_A, &"s".repeat(crate::WSPC_MAX_SURFACE_BYTES + 1));
    assert!(!validate_workspace_v1(&workspace(vec![session(
        "s",
        vec![tab("t", vec![bad_surface])],
    )])));
    let placements: Vec<Node> = (0..=crate::WSPC_MAX_PLACEMENTS)
        .map(|i| placement(&format!("p{i}"), IID_A, "main"))
        .collect();
    assert!(!validate_workspace_v1(&workspace(vec![session(
        "s",
        vec![tab("t", placements)],
    )])));
}

// --- schema units and vocabularies ---

#[test]
fn schema_units_expose_the_version_one_contract() {
    assert_eq!(crate::InstanceSchema.type_name(), "instance");
    assert_eq!(
        crate::InstanceSchema.fields(),
        &[
            ("app", FieldType::Required(NodeKind::String)),
            ("package", FieldType::Required(NodeKind::String)),
            ("mode", FieldType::Required(NodeKind::String)),
            ("project", FieldType::Optional(NodeKind::String)),
            ("phase", FieldType::Required(NodeKind::String)),
            ("params", FieldType::Required(NodeKind::String)),
            ("extension_points", FieldType::Required(NodeKind::List)),
        ]
    );
    assert_eq!(crate::WorkspaceSchema.type_name(), "workspace");
    assert_eq!(crate::SessionSchema.type_name(), "session");
    assert_eq!(
        crate::SessionSchema.fields(),
        &[
            ("id", FieldType::Required(NodeKind::String)),
            ("project", FieldType::Required(NodeKind::String)),
            ("title", FieldType::Required(NodeKind::String)),
            ("tabs", FieldType::Required(NodeKind::List)),
        ]
    );
    assert_eq!(crate::TabSchema.type_name(), "tab");
    assert_eq!(crate::PlacementSchema.type_name(), "placement");
    assert_eq!(crate::INSTANCE_MODES, ["pane", "project", "worker"]);
    assert_eq!(
        crate::INSTANCE_PHASES,
        ["starting", "running", "degraded", "failed", "closing"]
    );
    assert!(crate::InstanceDirectoryValidatorV1.validate(&directory(instance_record())));
    assert!(crate::WorkspaceValidatorV1.validate(&valid_workspace()));
}

// --- registry integration (SP-116) ---

#[test]
fn registries_accept_valid_trees_and_reject_violations() {
    let dir = directory(instance_record());
    assert!(validate_tree(&dir, &instances_registry_v1()).is_ok());
    let bad_dir = directory(mutate_instance_field("params", Node::string("x")));
    assert!(validate_tree(&bad_dir, &instances_registry_v1()).is_err());

    let ws = valid_workspace();
    assert!(validate_tree(&ws, &workspace_registry_v1()).is_ok());
    let bad_ws = workspace(vec![session("s", vec![]), session("s", vec![])]);
    assert!(validate_tree(&bad_ws, &workspace_registry_v1()).is_err());
    // Structural violations reject before the whole-tree validator.
    let missing_field = object(
        "session",
        &[
            ("id", Node::string("s")),
            ("project", Node::string(PROJECT)),
            ("title", Node::string("")),
        ],
    );
    assert!(validate_tree(&workspace(vec![missing_field]), &workspace_registry_v1()).is_err());
}

// WSR-2, WSR-3, WSR-26: `workspace.tab.kill` has its own canonical payloads.
#[test]
fn wsr26_tab_kill_wire_encoding_is_exact() {
    assert_eq!(crate::METHOD_TAB_KILL, "workspace.tab.kill");
    let request = crate::TabKillRequest {
        tab: "t".to_owned(),
    };
    assert_eq!(encode_canonical(&request), [1, 116]);
    assert_eq!(encode_canonical(&crate::TabKillResponse::Ok), [0]);
    assert_eq!(
        encode_canonical(&crate::TabKillResponse::Error(WorkspaceError::UnknownTab)),
        [1, 1]
    );
    let decoded: crate::TabKillRequest =
        crate::decode_canonical(&[1, 116]).expect("canonical request");
    assert_eq!(decoded, request);
}
