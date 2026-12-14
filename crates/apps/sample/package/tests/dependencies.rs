//! The sample guests depend only on the guest SDK (R5 exit check 3), and the
//! default shipping deck feature graph embeds no sample package (ROADMAP R5.8).
//!
//! Reads `cargo metadata`: the guests' direct non-dev dependencies are the
//! SDK alone, their resolved `wasm32-unknown-unknown` closure reaches no
//! `lattice-*` crate outside the SDK and the contracts it re-exports, and
//! the normal dependency closure of `lattice-deck` never reaches this crate.

#![expect(
    clippy::expect_used,
    reason = "test helpers fail loudly when cargo metadata is unavailable or malformed"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

use serde_json::Value;

/// Sample guest crates compiled into the committed components.
const GUEST_CRATES: [&str; 2] = ["lattice-sample-runner", "lattice-sample-viewer"];

/// The guest SDK: the only direct dependency a sample guest has.
const GUEST_SDK: &str = "lattice-app-guest";

/// The SDK and the public contracts it re-exports.
const SDK_CLOSURE: [&str; 4] = [
    "lattice-app-guest",
    "lattice-view-tree",
    "lattice-input-events",
    "lattice-sync-state",
];

/// Target the committed components are built for.
const GUEST_TARGET: &str = "wasm32-unknown-unknown";

/// The shipping GPUI deck binary.
const SHIPPING_DECK: &str = "lattice-deck";

fn cargo_metadata(extra: &[&str]) -> Value {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../Cargo.toml");
    let output = Command::new(env!("CARGO"))
        .args(["metadata", "--format-version", "1", "--offline"])
        .args(extra)
        .arg("--manifest-path")
        .arg(manifest)
        .output()
        .expect("cargo metadata runs");
    assert!(
        output.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("cargo metadata emits JSON")
}

/// Package id to (name, normal dependency ids) from a resolved graph.
fn normal_graph(metadata: &Value) -> BTreeMap<&str, (&str, Vec<&str>)> {
    let names: BTreeMap<&str, &str> = metadata["packages"]
        .as_array()
        .expect("packages array")
        .iter()
        .filter_map(|package| Some((package["id"].as_str()?, package["name"].as_str()?)))
        .collect();
    let nodes = metadata["resolve"]["nodes"]
        .as_array()
        .expect("resolve nodes");
    nodes
        .iter()
        .filter_map(|node| {
            let id = node["id"].as_str()?;
            let deps = node["deps"]
                .as_array()?
                .iter()
                .filter(|dep| {
                    dep["dep_kinds"]
                        .as_array()
                        .is_some_and(|kinds| kinds.iter().any(|kind| kind["kind"].is_null()))
                })
                .filter_map(|dep| dep["pkg"].as_str())
                .collect();
            Some((id, (*names.get(id)?, deps)))
        })
        .collect()
}

/// Names of every package in the normal dependency closure of `root`.
fn closure<'a>(
    graph: &BTreeMap<&'a str, (&'a str, Vec<&'a str>)>,
    root: &str,
) -> BTreeSet<&'a str> {
    let mut stack: Vec<&str> = graph
        .iter()
        .filter(|(_, (name, _))| *name == root)
        .map(|(id, _)| *id)
        .collect();
    assert_eq!(stack.len(), 1, "case={root} resolves to one package");
    let mut seen = BTreeSet::new();
    let mut names = BTreeSet::new();
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        let (name, deps) = graph.get(id).expect("resolved node exists");
        names.insert(*name);
        stack.extend(deps.iter().copied());
    }
    names
}

#[test]
fn sample_guests_depend_directly_on_the_guest_sdk_only() {
    let metadata = cargo_metadata(&["--no-deps"]);
    let packages = metadata["packages"].as_array().expect("packages array");
    for guest in GUEST_CRATES {
        let package = packages
            .iter()
            .find(|package| package["name"].as_str() == Some(guest))
            .unwrap_or_else(|| panic!("case={guest} missing from workspace"));
        let deps: Vec<&str> = package["dependencies"]
            .as_array()
            .expect("dependencies array")
            .iter()
            .filter(|dep| dep["kind"].as_str() != Some("dev"))
            .filter_map(|dep| dep["name"].as_str())
            .collect();
        assert_eq!(deps, [GUEST_SDK], "case={guest}");
    }
}

#[test]
fn sample_guest_closure_stays_inside_the_guest_sdk() {
    let metadata = cargo_metadata(&["--filter-platform", GUEST_TARGET]);
    let graph = normal_graph(&metadata);
    for guest in GUEST_CRATES {
        for name in closure(&graph, guest) {
            assert!(
                name == guest || !name.starts_with("lattice-") || SDK_CLOSURE.contains(&name),
                "case={guest} reaches {name}"
            );
        }
    }
}

#[test]
fn no_shipping_deck_embeds_the_sample_package() {
    let metadata = cargo_metadata(&[]);
    let graph = normal_graph(&metadata);
    let reached = closure(&graph, SHIPPING_DECK);
    for sample in ["lattice-sample-package"].iter().chain(&GUEST_CRATES) {
        assert!(!reached.contains(sample), "case={sample}");
    }
}
