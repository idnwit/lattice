//! DEMO-9 proof: the demo guests use only public view-tree, input-event, and
//! synchronized state-node contracts (`docs/specs/apps/00-demo.md`).
//!
//! Reads `cargo metadata` for the workspace and checks every direct, non-dev
//! `lattice-*` dependency of the demo guest crates against an allow list.

#![expect(
    clippy::expect_used,
    reason = "test helpers fail loudly when cargo metadata is unavailable or malformed"
)]

use std::path::Path;
use std::process::Command;

use serde_json::Value;

/// Demo guest crates compiled into the committed components.
const GUEST_CRATES: [&str; 3] = [
    "lattice-demo-runner",
    "lattice-demo-viewer",
    "lattice-demo-common",
];

/// Public contracts the guests may use, plus the demo's own pure logic crate.
const ALLOWED_LATTICE_DEPS: [&str; 4] = [
    "lattice-view-tree",
    "lattice-input-events",
    "lattice-sync-state",
    "lattice-demo-common",
];

fn workspace_metadata() -> Value {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../Cargo.toml");
    let output = Command::new(env!("CARGO"))
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--offline",
        ])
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

fn non_dev_lattice_deps(package: &Value) -> Vec<&str> {
    package["dependencies"]
        .as_array()
        .expect("dependencies array")
        .iter()
        .filter(|dep| dep["kind"].as_str() != Some("dev"))
        .filter_map(|dep| dep["name"].as_str())
        .filter(|name| name.starts_with("lattice-"))
        .collect()
}

#[test]
fn demo_guests_use_only_public_view_tree_input_and_state_contracts_demo_9() {
    let metadata = workspace_metadata();
    let packages = metadata["packages"].as_array().expect("packages array");
    for guest in GUEST_CRATES {
        let package = packages
            .iter()
            .find(|package| package["name"].as_str() == Some(guest))
            .unwrap_or_else(|| panic!("case={guest} missing from workspace"));
        for dep in non_dev_lattice_deps(package) {
            assert!(
                ALLOWED_LATTICE_DEPS.contains(&dep),
                "case={guest} uses non-public lattice crate {dep}"
            );
        }
    }
}
