//! Offline drift check: the committed stats package matches a rebuild.
#![expect(
    clippy::expect_used,
    reason = "test helpers fail loudly when committed files are unreadable"
)]

use std::fs;
use std::path::{Path, PathBuf};

use lattice_app_package::{InstanceMode, Package, PackageId, Runner};
use lattice_app_package_build::{build_package, manifest_from_toml};
use lattice_stats_package::{
    APP_ID, CANONICAL_PACKAGE_ID, METRICS_DOMAIN_TYPE, PACKAGE_BYTES, RUNNER_COMPONENT,
    SCHEMA_VERSION, VIEWER_COMPONENT, stats_registry,
};
use lattice_wasm_engine::{AsyncRunnerGrants, AsyncWasmEngine, EngineLimits, ViewerGrants};

const WRITE_ENV: &str = "LATTICE_STATS_WRITE_PACKAGE";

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
    .expect("the stats package builds")
}

#[test]
fn authored_manifest_is_the_stats_spec_package() {
    let manifest = manifest_from_toml(&authored_manifest()).expect("manifest.toml is valid");
    assert_eq!(manifest.id(), APP_ID);
    assert_eq!(manifest.api(), "lattice:app@1.4.0");
    assert_eq!(manifest.instance_mode(), InstanceMode::Worker);
    assert_eq!(manifest.runner(), Runner::Wasm);
    assert_eq!(manifest.tick_interval_ms(), Some(5000));
    assert!(manifest.capabilities().iter().any(|c| c.name() == "timer"));
    assert!(manifest.capabilities().iter().any(|c| c.name() == "fs"));
    let fs_capability = manifest
        .capabilities()
        .iter()
        .find(|c| c.name() == "fs")
        .expect("fs capability present");
    assert!(
        fs_capability.resources().iter().any(|r| {
            r.level().as_str() == "global"
                && r.target() == "/proc/self/mountinfo"
                && r.access().as_str() == "read"
        }),
        "case=mountinfo-read"
    );
    assert!(
        fs_capability.resources().iter().any(|r| {
            r.level().as_str() == "global" && r.target() == "/" && r.access().as_str() == "statvfs"
        }),
        "case=root-statvfs"
    );
}

#[test]
fn committed_package_matches_a_rebuild_and_verifies() {
    let package = rebuild();
    let bytes = package.encode();
    let id = PackageId::of_bytes(&bytes);
    let bytes_path = crate_path("components/stats.package");
    let id_path = crate_path("components/stats.package.id");
    if std::env::var_os(WRITE_ENV).is_some() {
        fs::write(&bytes_path, &bytes).expect("stats.package is writable");
        fs::write(&id_path, format!("{id}\n")).expect("stats.package.id is writable");
    }
    let committed = fs::read(&bytes_path).expect("stats.package is committed");
    let committed_id = fs::read_to_string(&id_path).expect("stats.package.id is committed");
    assert!(committed == bytes, "stats package drifted; run regen.sh");
    assert_eq!(committed_id.trim(), id.to_string());
    let parsed = PackageId::parse(committed_id.trim()).expect("committed id parses");
    let decoded =
        Package::decode_verified(&committed, &parsed).expect("committed package verifies");
    assert_eq!(decoded, package);
}

#[test]
fn committed_components_compile_under_the_1_4_worlds() {
    let manifest = manifest_from_toml(&authored_manifest()).expect("manifest");
    let engine = AsyncWasmEngine::new(EngineLimits::default()).expect("async engine");
    let grants = AsyncRunnerGrants::from_manifest_v1_4(
        manifest.api_version().major,
        manifest.api_version().minor,
        manifest.spawn().len(),
        manifest
            .capabilities()
            .iter()
            .filter(|cap| cap.name() == "fs")
            .count(),
        0,
        true,
        true,
    );
    engine
        .compile_runner_v1_4(RUNNER_COMPONENT, grants)
        .expect("runner component compiles");
    let viewer_grants = ViewerGrants::from_manifest(
        manifest.api_version().major,
        manifest.api_version().minor,
        manifest.settings().len(),
        manifest.queries().len(),
        true,
    );
    engine
        .compile_viewer_v1_4(VIEWER_COMPONENT, viewer_grants)
        .expect("viewer component compiles");
}

#[test]
fn package_constants_and_registry_are_exposed() {
    assert_eq!(APP_ID, "dev.lattice.stats");
    assert_eq!(SCHEMA_VERSION, 1);
    assert_eq!(METRICS_DOMAIN_TYPE, "metrics_history");
    assert!(!PACKAGE_BYTES.is_empty());
    assert_eq!(CANONICAL_PACKAGE_ID.trim().len(), 64);
    drop(stats_registry());
}
