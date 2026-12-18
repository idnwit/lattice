//! Offline drift check: the committed files package matches a rebuild.
#![expect(
    clippy::expect_used,
    reason = "test helpers fail loudly when committed files are unreadable"
)]

use std::fs;
use std::path::{Path, PathBuf};

use lattice_app_package::{InstanceMode, Package, PackageId, Runner};
use lattice_app_package_build::{build_package, manifest_from_toml};
use lattice_files_package::{
    APP_ID, CANONICAL_PACKAGE_ID, FILES_TYPE_NAME, PACKAGE_BYTES, RUNNER_COMPONENT, SCHEMA_VERSION,
    VIEWER_COMPONENT, files_registry,
};
use lattice_wasm_engine::{EngineLimits, RunnerGrants, ViewerGrants, WasmEngine};

const WRITE_ENV: &str = "LATTICE_FILES_WRITE_PACKAGE";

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
    .expect("the files package builds")
}

#[test]
fn authored_manifest_is_the_files_spec_package() {
    let manifest = manifest_from_toml(&authored_manifest()).expect("manifest.toml is valid");
    assert_eq!(manifest.id(), APP_ID);
    assert_eq!(manifest.api(), "lattice:app@1.2.0");
    assert_eq!(manifest.instance_mode(), InstanceMode::Project);
    assert_eq!(manifest.runner(), Runner::Wasm);
    assert_eq!(manifest.extension_points(), ["tools"]);
    assert_eq!(manifest.capabilities().len(), 1);
    assert_eq!(manifest.capabilities()[0].name(), "fs-read");
    assert_eq!(manifest.capabilities()[0].resources().len(), 1);
    assert_eq!(manifest.capabilities()[0].resources()[0].target(), "");
}

#[test]
fn committed_package_matches_a_rebuild_and_verifies() {
    let package = rebuild();
    let bytes = package.encode();
    let id = PackageId::of_bytes(&bytes);
    let bytes_path = crate_path("components/files.package");
    let id_path = crate_path("components/files.package.id");
    if std::env::var_os(WRITE_ENV).is_some() {
        fs::write(&bytes_path, &bytes).expect("files.package is writable");
        fs::write(&id_path, format!("{id}\n")).expect("files.package.id is writable");
    }
    let committed = fs::read(&bytes_path).expect("files.package is committed");
    let committed_id = fs::read_to_string(&id_path).expect("files.package.id is committed");
    assert!(committed == bytes, "files package drifted; run regen.sh");
    assert_eq!(committed_id.trim(), id.to_string());
    let parsed = PackageId::parse(committed_id.trim()).expect("committed id parses");
    let decoded =
        Package::decode_verified(&committed, &parsed).expect("committed package verifies");
    assert_eq!(decoded, package);
}

#[test]
fn committed_components_compile_under_the_1_2_worlds() {
    let manifest = manifest_from_toml(&authored_manifest()).expect("manifest");
    let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
    let version = manifest.api_version();
    let fs_read_count = manifest
        .capabilities()
        .iter()
        .filter(|cap| cap.name() == "fs-read")
        .count();
    let grants = RunnerGrants::from_manifest_with_fs(
        version.major,
        version.minor,
        manifest.spawn().len(),
        fs_read_count,
        true,
    );
    engine
        .compile_runner_v1_2(RUNNER_COMPONENT, grants)
        .expect("runner component compiles");
    let viewer_grants = ViewerGrants::from_manifest(
        version.major,
        version.minor,
        manifest.settings().len(),
        manifest.queries().len(),
        true,
    );
    engine
        .compile_viewer_v1_2(VIEWER_COMPONENT, viewer_grants)
        .expect("viewer component compiles");
}

#[test]
fn package_constants_and_registry_are_exposed() {
    assert_eq!(APP_ID, "dev.lattice.files");
    assert_eq!(SCHEMA_VERSION, 1);
    assert_eq!(FILES_TYPE_NAME, "files_state");
    assert!(!PACKAGE_BYTES.is_empty());
    assert_eq!(CANONICAL_PACKAGE_ID.trim().len(), 64);
    drop(files_registry());
}
