//! Offline drift check: the committed canonical package matches a rebuild.
//!
//! The test rebuilds the sample package from `manifest.toml` and the
//! committed components through the package build step (PP-35), then
//! compares it with `components/sample.package` and its identifier in
//! `components/sample.package.id`. `regen.sh` rewrites both by running this
//! test with `LATTICE_SAMPLE_WRITE_PACKAGE=1`. It reads the files from disk,
//! not the crate constants, so a write run checks what it wrote.

#![expect(
    clippy::expect_used,
    reason = "test helpers fail loudly when committed files are unreadable"
)]

use std::fs;
use std::path::{Path, PathBuf};

use lattice_app_package::{InstanceMode, Package, PackageId, Runner};
use lattice_app_package_build::{build_package, manifest_from_toml};
use lattice_sample_package::{APP_ID, RUNNER_COMPONENT, VIEWER_COMPONENT};

const WRITE_ENV: &str = "LATTICE_SAMPLE_WRITE_PACKAGE";
const REGEN_HINT: &str = "sample package drifted: run crates/apps/sample/package/regen.sh";

fn crate_path(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(relative)
}

fn authored_manifest() -> String {
    fs::read_to_string(crate_path("manifest.toml")).expect("manifest.toml is committed")
}

fn rebuild() -> Package {
    build_package(
        &authored_manifest(),
        Some(RUNNER_COMPONENT.to_vec()),
        VIEWER_COMPONENT.to_vec(),
    )
    .expect("the sample package builds")
}

#[test]
fn authored_manifest_is_a_pane_app_with_a_runner() {
    let manifest = manifest_from_toml(&authored_manifest()).expect("manifest.toml is valid");
    assert_eq!(manifest.id(), APP_ID);
    assert_eq!(manifest.api(), "lattice:app@1.0.0");
    assert_eq!(manifest.instance_mode(), InstanceMode::Pane);
    assert_eq!(manifest.runner(), Runner::Wasm);
    assert!(manifest.extension_points().is_empty());
}

#[test]
fn committed_package_matches_a_rebuild_and_verifies() {
    let package = rebuild();
    let bytes = package.encode();
    let id = PackageId::of_bytes(&bytes);
    let bytes_path = crate_path("components/sample.package");
    let id_path = crate_path("components/sample.package.id");
    if std::env::var_os(WRITE_ENV).is_some() {
        fs::write(&bytes_path, &bytes).expect("sample.package is writable");
        fs::write(&id_path, format!("{id}\n")).expect("sample.package.id is writable");
    }
    let committed = fs::read(&bytes_path).expect("sample.package is committed");
    let committed_id = fs::read_to_string(&id_path).expect("sample.package.id is committed");
    assert!(committed == bytes, "{REGEN_HINT}");
    assert_eq!(committed_id.trim(), id.to_string(), "{REGEN_HINT}");
    let parsed = PackageId::parse(committed_id.trim()).expect("committed id parses");
    let decoded =
        Package::decode_verified(&committed, &parsed).expect("committed package verifies");
    assert_eq!(decoded, package);
}
