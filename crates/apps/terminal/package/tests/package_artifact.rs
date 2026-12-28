//! Offline drift check: the committed terminal package matches a rebuild.
#![expect(
    clippy::expect_used,
    reason = "test helpers fail loudly when committed files are unreadable"
)]

use std::fs;
use std::path::{Path, PathBuf};

use lattice_app_package::{InstanceMode, Package, PackageId, Runner, SettingValue};
use lattice_app_package_build::{build_package, manifest_from_toml};
use lattice_terminal_package::{
    APP_ID, CANONICAL_PACKAGE_ID, GRID_SCREEN_TYPE_NAME, GRID_SCREEN_VERSION, PACKAGE_BYTES,
    RUNNER_COMPONENT, SCHEMA_VERSION, SCROLL_SPEED_SETTING, TERMINAL_TYPE_NAME, VIEWER_COMPONENT,
    terminal_registry,
};
use lattice_wasm_engine::{EngineLimits, RunnerGrants, ViewerGrants, WasmEngine};

const WRITE_ENV: &str = "LATTICE_TERMINAL_WRITE_PACKAGE";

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
    .expect("the terminal package builds")
}

#[test]
fn authored_manifest_is_the_terminal_spec_package() {
    let manifest = manifest_from_toml(&authored_manifest()).expect("manifest.toml is valid");
    assert_eq!(manifest.id(), APP_ID);
    assert_eq!(manifest.api(), "lattice:app@1.1.0");
    assert_eq!(manifest.instance_mode(), InstanceMode::Pane);
    assert_eq!(manifest.runner(), Runner::Wasm);
    assert_eq!(manifest.spawn().len(), 1);
    assert_eq!(manifest.spawn()[0].name(), "shell");
    assert_eq!(manifest.spawn()[0].argv(), ["$SHELL", "-l"]);
    let int = SettingValue::Int;
    let settings: Vec<_> = manifest
        .settings()
        .iter()
        .map(|setting| {
            let bounds = (setting.min(), setting.max());
            (setting.name(), bounds, setting.default_value().clone())
        })
        .collect();
    assert_eq!(
        settings,
        [
            ("font_size", (Some(8), Some(32)), int(13)),
            (SCROLL_SPEED_SETTING, (Some(25), Some(400)), int(100)),
        ]
    );
    assert_eq!(manifest.queries(), ["clipboard_text", "scrollback_before"]);
}

#[test]
fn committed_package_matches_a_rebuild_and_verifies() {
    let package = rebuild();
    let bytes = package.encode();
    let id = PackageId::of_bytes(&bytes);
    let bytes_path = crate_path("components/terminal.package");
    let id_path = crate_path("components/terminal.package.id");
    if std::env::var_os(WRITE_ENV).is_some() {
        fs::write(&bytes_path, &bytes).expect("terminal.package is writable");
        fs::write(&id_path, format!("{id}\n")).expect("terminal.package.id is writable");
    }
    let committed = fs::read(&bytes_path).expect("terminal.package is committed");
    let committed_id = fs::read_to_string(&id_path).expect("terminal.package.id is committed");
    assert!(committed == bytes, "terminal package drifted; run regen.sh");
    assert_eq!(committed_id.trim(), id.to_string());
    let parsed = PackageId::parse(committed_id.trim()).expect("committed id parses");
    let decoded =
        Package::decode_verified(&committed, &parsed).expect("committed package verifies");
    assert_eq!(decoded, package);
}

#[test]
fn committed_components_compile_under_the_1_1_worlds() {
    let manifest = manifest_from_toml(&authored_manifest()).expect("manifest");
    let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
    let version = manifest.api_version();
    let grants =
        RunnerGrants::from_manifest(version.major, version.minor, manifest.spawn().len(), true);
    engine
        .compile_runner_v1_1(RUNNER_COMPONENT, grants)
        .expect("runner component compiles");
    let viewer_grants = ViewerGrants::from_manifest(
        version.major,
        version.minor,
        manifest.settings().len(),
        manifest.queries().len(),
        true,
    );
    engine
        .compile_viewer_v1_1(VIEWER_COMPONENT, viewer_grants)
        .expect("viewer component compiles");
}

#[test]
fn package_constants_and_registry_are_exposed() {
    assert_eq!(APP_ID, "dev.lattice.terminal");
    assert_eq!(SCHEMA_VERSION, 1);
    assert_eq!(GRID_SCREEN_TYPE_NAME, "dev.lattice.terminal.grid_screen");
    assert_eq!(GRID_SCREEN_VERSION, 2);
    assert_eq!(TERMINAL_TYPE_NAME, "terminal_state");
    assert!(!PACKAGE_BYTES.is_empty());
    assert_eq!(CANONICAL_PACKAGE_ID.trim().len(), 64);
    let _ = terminal_registry();
}
