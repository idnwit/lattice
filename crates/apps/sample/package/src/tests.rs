use lattice_app_package::{InstanceMode, Package, PackageId};

use crate::{APP_ID, CANONICAL_PACKAGE_ID, PACKAGE_BYTES, RUNNER_COMPONENT, VIEWER_COMPONENT};

/// WASM binary magic followed by the component-model version and layer.
const COMPONENT_PREAMBLE: [u8; 8] = [0x00, 0x61, 0x73, 0x6d, 0x0d, 0x00, 0x01, 0x00];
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
            bytes.len() <= MAX_COMPONENT_BYTES,
            "case={name} len={}",
            bytes.len()
        );
    }
    assert_ne!(RUNNER_COMPONENT, VIEWER_COMPONENT);
}

#[test]
fn embedded_package_verifies_and_is_a_pane_app() {
    let id = PackageId::parse(CANONICAL_PACKAGE_ID).expect("committed id parses");
    let package = Package::decode_verified(PACKAGE_BYTES, &id).expect("package verifies");
    assert_eq!(package.manifest().id(), APP_ID);
    assert_eq!(package.manifest().instance_mode(), InstanceMode::Pane);
    assert_eq!(package.runner(), Some(RUNNER_COMPONENT));
    assert_eq!(package.viewer(), VIEWER_COMPONENT);
}
