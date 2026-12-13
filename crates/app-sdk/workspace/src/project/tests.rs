use super::*;
use crate::{RpcCodecError, decode_canonical, encode_canonical};
use std::collections::BTreeMap;

const ID: &str = "5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a";

fn record(name: &str, folder: &str) -> Node {
    Node::Object(ObjectNode {
        type_name: "project".to_owned(),
        fields: BTreeMap::from([
            ("name".to_owned(), Node::string(name)),
            ("folder".to_owned(), Node::string(folder)),
        ]),
    })
}

fn map(entries: Vec<(String, Node)>) -> Node {
    Node::Map(entries.into_iter().collect())
}

#[test]
fn pjr8_project_error_variant_indices_have_golden_bytes() {
    let variants = [
        ProjectError::InvalidFolder,
        ProjectError::FolderDenied,
        ProjectError::BoundsExceeded,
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
    assert_eq!(
        decode_canonical::<ProjectError>(&[3]),
        Err(RpcCodecError::Decode),
        "case=unknown_variant"
    );
}

#[test]
fn names_are_exact() {
    assert_eq!(METHOD_PROJECT_CREATE, "project.create");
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
    ];
    for (name, tree) in cases {
        assert!(validate_projects_v1(&tree), "case={name}");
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
    let too_many = map((0..=PRJ_MAX_PROJECTS)
        .map(|index| (format!("{index:032x}"), record("w", "/w")))
        .collect());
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
        ("too_many", too_many),
    ];
    for (name, tree) in cases {
        assert!(!validate_projects_v1(&tree), "case={name}");
    }
}
