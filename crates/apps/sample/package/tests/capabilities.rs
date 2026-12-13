//! R5 exit check 3: the sample declares no capability, and the build step
//! refuses its manifest once any capability section is added (MF-15,
//! MF-16). The runtime half, an ungranted import refused (WR-19, WA-2), is
//! in the `provisioning` tests of `lattice-app-runtime`.

#![expect(
    clippy::expect_used,
    reason = "test helpers fail loudly when committed files are unreadable"
)]

use std::fs;
use std::path::Path;

use lattice_app_package_build::{BuildError, build_package};
use lattice_sample_package::{RUNNER_COMPONENT, VIEWER_COMPONENT};

/// Every section of the MF invalid-section table, as authored TOML.
const CAPABILITY_SECTIONS: [(&str, &str); 4] = [
    ("spawn", "[[spawn]]\ncmd = \"sh\"\n"),
    ("settings", "[settings.theme]\nkind = \"x\"\n"),
    ("ports", "[ports.web]\nport = 80\n"),
    ("permissions", "[permissions]\n"),
];

fn authored_manifest() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("manifest.toml");
    fs::read_to_string(path).expect("manifest.toml is committed")
}

fn build(manifest: &str) -> Result<(), BuildError> {
    let runner = Some(RUNNER_COMPONENT.to_vec());
    build_package(manifest, runner, VIEWER_COMPONENT.to_vec()).map(drop)
}

#[test]
fn the_sample_manifest_declares_no_capability_and_builds() {
    assert_eq!(build(&authored_manifest()), Ok(()));
}

#[test]
fn the_sample_manifest_with_any_capability_section_is_refused_mf_15() {
    for (name, section) in CAPABILITY_SECTIONS {
        let manifest = format!("{}\n{section}", authored_manifest());
        assert_eq!(
            build(&manifest),
            Err(BuildError::CapabilitySection),
            "case={name}"
        );
    }
}
