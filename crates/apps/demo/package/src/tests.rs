use lattice_app_package::{Package, PackageId};

use crate::{
    APP_ID, CANONICAL_PACKAGE_ID, PACKAGE_BYTES, PACKAGE_ID, RUNNER_COMPONENT, SCHEMA_VERSION,
    VIEWER_COMPONENT,
};

/// WASM binary magic followed by the component-model version and layer.
const COMPONENT_PREAMBLE: [u8; 8] = [0x00, 0x61, 0x73, 0x6d, 0x0d, 0x00, 0x01, 0x00];
const MIN_COMPONENT_BYTES: usize = 16 * 1024;
const MAX_COMPONENT_BYTES: usize = 512 * 1024;

#[test]
fn committed_components_are_bounded_wasm_components() {
    for (name, bytes) in [("runner", RUNNER_COMPONENT), ("viewer", VIEWER_COMPONENT)] {
        assert_eq!(
            bytes.get(..COMPONENT_PREAMBLE.len()),
            Some(COMPONENT_PREAMBLE.as_slice()),
            "case={name}"
        );
        assert!(
            (MIN_COMPONENT_BYTES..=MAX_COMPONENT_BYTES).contains(&bytes.len()),
            "case={name} len={}",
            bytes.len()
        );
    }
}

#[test]
fn runner_and_viewer_are_distinct_components() {
    assert_ne!(RUNNER_COMPONENT, VIEWER_COMPONENT);
}

#[test]
fn package_identity_matches_demo_spec_demo_13() {
    assert_eq!(APP_ID, "dev.lattice.demo");
    assert!(PACKAGE_ID.starts_with(APP_ID));
    assert_eq!(SCHEMA_VERSION, 1);
}

#[test]
fn embedded_package_verifies_against_its_id_and_carries_the_components() {
    let id = PackageId::parse(CANONICAL_PACKAGE_ID).expect("committed id parses");
    let package = Package::decode_verified(PACKAGE_BYTES, &id).expect("package verifies");
    assert_eq!(package.manifest().id(), APP_ID);
    assert_eq!(package.runner(), Some(RUNNER_COMPONENT));
    assert_eq!(package.viewer(), VIEWER_COMPONENT);
}
