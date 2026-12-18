use super::*;
use crate::{RpcCodecError, decode_canonical, encode_canonical};
use std::collections::BTreeMap;

const ID: &str = "5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a";

fn record(name: &str, folder: &str) -> Node {
    record_at(name, folder, 1.0)
}

fn record_at(name: &str, folder: &str, created: f64) -> Node {
    Node::Object(ObjectNode {
        type_name: "project".to_owned(),
        fields: BTreeMap::from([
            ("name".to_owned(), Node::string(name)),
            ("folder".to_owned(), Node::string(folder)),
            ("created".to_owned(), Node::number(created).expect("number")),
        ]),
    })
}

const ID2: &str = "6b6b6b6b6b6b6b6b6b6b6b6b6b6b6b6b";

fn map(entries: Vec<(String, Node)>) -> Node {
    Node::Map(entries.into_iter().collect())
}

#[test]
fn pjr8_project_error_variant_indices_have_golden_bytes() {
    let variants = [
        ProjectError::InvalidFolder,
        ProjectError::FolderDenied,
        ProjectError::BoundsExceeded,
        ProjectError::DuplicateName,
        ProjectError::UnknownProject,
        ProjectError::HasSessions,
    ];
    for (index, error) in variants.into_iter().enumerate() {
        assert_eq!(encode_canonical(&error), [index as u8], "index={index}");
    }
}

#[test]
fn pjr2_pjr4_payloads_have_golden_bytes() {
    let request = ProjectCreateRequest {
        name: "n".to_owned(),
        folder: "/f".to_owned(),
    };
    assert_eq!(encode_canonical(&request), [1, b'n', 2, b'/', b'f']);
    let ok = ProjectCreateResponse::Ok("i".to_owned());
    assert_eq!(encode_canonical(&ok), [0, 1, b'i']);
    let refused = ProjectCreateResponse::Error(ProjectError::FolderDenied);
    assert_eq!(encode_canonical(&refused), [1, 1]);
    let rename = ProjectRenameRequest {
        project: "p".to_owned(),
        name: "n".to_owned(),
    };
    assert_eq!(encode_canonical(&rename), [1, b'p', 1, b'n']);
    assert_eq!(encode_canonical(&ProjectRenameResponse::Ok), [0]);
    assert_eq!(
        encode_canonical(&ProjectRenameResponse::Error(ProjectError::UnknownProject)),
        [1, 4]
    );
    let remove = ProjectRemoveRequest {
        project: "p".to_owned(),
    };
    assert_eq!(encode_canonical(&remove), [1, b'p']);
    assert_eq!(encode_canonical(&ProjectRemoveResponse::Ok), [0]);
    assert_eq!(
        encode_canonical(&ProjectRemoveResponse::Error(ProjectError::HasSessions)),
        [1, 5]
    );
    assert_eq!(
        decode_canonical::<ProjectError>(&[6]),
        Err(RpcCodecError::Decode),
        "case=unknown_variant"
    );
}

#[test]
fn names_are_exact() {
    assert_eq!(METHOD_PROJECT_CREATE, "project.create");
    assert_eq!(METHOD_PROJECT_RENAME, "project.rename");
    assert_eq!(METHOD_PROJECT_REMOVE, "project.remove");
    assert_eq!(PROJECTS_STREAM, "/projects");
}

#[test]
fn pj24_validator_accepts_valid_trees() {
    let cases = [
        ("empty", map(Vec::new())),
        (
            "one",
            map(vec![(ID.to_owned(), record("work", "/home/u/work"))]),
        ),
        ("empty_name", map(vec![(ID.to_owned(), record("", "/"))])),
        (
            "two_distinct",
            map(vec![
                (ID.to_owned(), record_at("a", "/a", 1.0)),
                (ID2.to_owned(), record_at("b", "/b", 2.0)),
            ]),
        ),
    ];
    for (name, tree) in cases {
        assert!(validate_projects_v1(&tree), "case={name}");
    }
}

// PJ-45: the created ordinal is a positive finite integer no greater
/// than 2^53.
#[test]
fn pj45_created_ordinal_bounds_are_exact() {
    for (name, created) in [
        ("zero", 0.0),
        ("negative", -1.0),
        ("fractional", 1.5),
        ("infinite", f64::INFINITY),
        ("beyond_2^53", f64::powi(2.0, 53) + 2.0),
    ] {
        let tree = map(vec![(ID.to_owned(), record_at("w", "/w", created))]);
        assert!(!validate_projects_v1(&tree), "case=created_{name}");
    }
    for (name, created) in [("one", 1.0), ("at_2^53", f64::powi(2.0, 53))] {
        let tree = map(vec![(ID.to_owned(), record_at("w", "/w", created))]);
        assert!(validate_projects_v1(&tree), "case=created_{name}");
    }
}

#[test]
fn pj24_validator_refuses_invalid_trees() {
    let long_name = "n".repeat(PRJ_MAX_NAME_BYTES + 1);
    let long_folder = format!("/{}", "f".repeat(PRJ_MAX_FOLDER_BYTES));
    let mut extra = record("w", "/w");
    if let Node::Object(object) = &mut extra {
        object.fields.insert("id".to_owned(), Node::string(ID));
    }
    let mut missing = record("w", "/w");
    if let Node::Object(object) = &mut missing {
        object.fields.remove("folder");
    }
    let mut wrong_type = record("w", "/w");
    if let Node::Object(object) = &mut wrong_type {
        object.type_name = "session".to_owned();
    }
    let mut bad_created_kind = record("w", "/w");
    if let Node::Object(object) = &mut bad_created_kind {
        object
            .fields
            .insert("created".to_owned(), Node::string("1"));
    }
    let cases = [
        ("root_not_map", Node::List(Vec::new())),
        ("bad_key", map(vec![("XYZ".to_owned(), record("w", "/w"))])),
        (
            "upper_key",
            map(vec![(ID.to_uppercase(), record("w", "/w"))]),
        ),
        (
            "relative_folder",
            map(vec![(ID.to_owned(), record("w", "w"))]),
        ),
        (
            "long_name",
            map(vec![(ID.to_owned(), record(&long_name, "/w"))]),
        ),
        (
            "long_folder",
            map(vec![(ID.to_owned(), record("w", &long_folder))]),
        ),
        ("extra_field", map(vec![(ID.to_owned(), extra)])),
        ("missing_field", map(vec![(ID.to_owned(), missing)])),
        ("wrong_type", map(vec![(ID.to_owned(), wrong_type)])),
        ("not_object", map(vec![(ID.to_owned(), Node::string("x"))])),
        (
            "created_wrong_kind",
            map(vec![(ID.to_owned(), bad_created_kind)]),
        ),
    ];
    for (name, tree) in cases {
        assert!(!validate_projects_v1(&tree), "case={name}");
    }
}

// PJ-24: the cross-record checks of the table — count bound, byte-exact
/// name uniqueness (PJ-47), and ordinal uniqueness (PJ-45).
#[test]
fn pj24_validator_refuses_cross_record_violations() {
    let too_many = map((0..=PRJ_MAX_PROJECTS)
        .map(|index| {
            (
                format!("{index:032x}"),
                record_at(&format!("w{index}"), "/w", index as f64 + 1.0),
            )
        })
        .collect());
    let duplicate_name = map(vec![
        (ID.to_owned(), record_at("w", "/a", 1.0)),
        (ID2.to_owned(), record_at("w", "/b", 2.0)),
    ]);
    let duplicate_created = map(vec![
        (ID.to_owned(), record_at("a", "/a", 1.0)),
        (ID2.to_owned(), record_at("b", "/b", 1.0)),
    ]);
    let cases = [
        ("too_many", too_many),
        ("duplicate_name", duplicate_name),
        ("duplicate_created", duplicate_created),
    ];
    for (name, tree) in cases {
        assert!(!validate_projects_v1(&tree), "case={name}");
    }
}
