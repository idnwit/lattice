//! DEMO-9 proof: the demo guests use only public view-tree, input-event, and
//! synchronized state-node contracts (`docs/specs/apps/00-demo.md`), reached
//! through the `lattice-app-guest` SDK that re-exports them.
//!
//! Reads `cargo metadata` for the workspace and checks every direct, non-dev
//! `lattice-*` dependency of the demo guest crates against an allow list. A
//! second check proves the guest exports come from the SDK, never from a
//! direct `wit-bindgen` dependency. A third walks the resolved normal
//! dependency closure for `wasm32-unknown-unknown`, so no other `lattice-*`
//! crate enters the components transitively, the SDK's edges included.

#![expect(
    clippy::expect_used,
    reason = "test helpers fail loudly when cargo metadata is unavailable or malformed"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

use serde_json::Value;

/// Demo guest crates compiled into the committed components.
const GUEST_CRATES: [&str; 3] = [
    "lattice-demo-runner",
    "lattice-demo-viewer",
    "lattice-demo-common",
];

/// Guest crates that export a WIT world.
const EXPORTING_CRATES: [&str; 2] = ["lattice-demo-runner", "lattice-demo-viewer"];

/// The guest SDK owning the WIT export boundary.
const GUEST_SDK: &str = "lattice-app-guest";

/// Public contracts the guests may use, the guest SDK re-exporting them, and
/// the demo's own pure logic crate.
const ALLOWED_LATTICE_DEPS: [&str; 5] = [
    "lattice-app-guest",
    "lattice-view-tree",
    "lattice-input-events",
    "lattice-sync-state",
    "lattice-demo-common",
];

/// Target the committed components are built for.
const GUEST_TARGET: &str = "wasm32-unknown-unknown";

fn workspace_metadata() -> Value {
    cargo_metadata(&["--no-deps"])
}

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

fn non_dev_deps(package: &Value) -> Vec<&str> {
    package["dependencies"]
        .as_array()
        .expect("dependencies array")
        .iter()
        .filter(|dep| dep["kind"].as_str() != Some("dev"))
        .filter_map(|dep| dep["name"].as_str())
        .collect()
}

fn non_dev_lattice_deps(package: &Value) -> Vec<&str> {
    non_dev_deps(package)
        .into_iter()
        .filter(|name| name.starts_with("lattice-"))
        .collect()
}

fn find_package<'a>(packages: &'a [Value], name: &str) -> Option<&'a Value> {
    packages
        .iter()
        .find(|package| package["name"].as_str() == Some(name))
}

#[test]
fn demo_guests_use_only_public_view_tree_input_and_state_contracts_demo_9() {
    let metadata = workspace_metadata();
    let packages = metadata["packages"].as_array().expect("packages array");
    for guest in GUEST_CRATES {
        let package = find_package(packages, guest)
            .unwrap_or_else(|| panic!("case={guest} missing from workspace"));
        for dep in non_dev_lattice_deps(package) {
            assert!(
                ALLOWED_LATTICE_DEPS.contains(&dep),
                "case={guest} uses non-public lattice crate {dep}"
            );
        }
    }
}

#[test]
fn demo_guests_export_through_the_guest_sdk_not_wit_bindgen() {
    let metadata = workspace_metadata();
    let packages = metadata["packages"].as_array().expect("packages array");
    for guest in GUEST_CRATES {
        let deps = non_dev_deps(
            find_package(packages, guest)
                .unwrap_or_else(|| panic!("case={guest} missing from workspace")),
        );
        assert!(
            !deps.contains(&"wit-bindgen"),
            "case={guest} depends on wit-bindgen directly"
        );
    }
    for guest in EXPORTING_CRATES {
        let deps = non_dev_deps(
            find_package(packages, guest)
                .unwrap_or_else(|| panic!("case={guest} missing from workspace")),
        );
        assert!(
            deps.contains(&GUEST_SDK),
            "case={guest} does not depend on {GUEST_SDK}"
        );
    }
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

#[test]
fn demo_guest_dependency_closure_stays_inside_demo_9_allow_list() {
    let metadata = cargo_metadata(&["--filter-platform", GUEST_TARGET]);
    let graph = normal_graph(&metadata);
    for guest in GUEST_CRATES {
        let mut stack: Vec<&str> = graph
            .iter()
            .filter(|(_, (name, _))| *name == guest)
            .map(|(id, _)| *id)
            .collect();
        assert_eq!(stack.len(), 1, "case={guest} resolves to one package");
        let mut seen = BTreeSet::new();
        while let Some(id) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            let (name, deps) = graph.get(id).expect("resolved node exists");
            assert!(
                *name == guest
                    || !name.starts_with("lattice-")
                    || ALLOWED_LATTICE_DEPS.contains(name),
                "case={guest} reaches non-public lattice crate {name}"
            );
            stack.extend(deps.iter().copied());
        }
    }
}
