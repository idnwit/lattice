use lattice_rpc::MAX_FRAME_LEN;
use serde::Serialize;

use crate::{
    EXTENSION_POINTS, InstanceMode, MAX_PACKAGE_BYTES, Manifest, PACKAGE_ID_LEN,
    PKG_MAX_CACHE_BYTES, PKG_MAX_CACHED_PACKAGES, PKG_MAX_INVENTORY, Package, PackageError,
    PackageId, Runner, select,
};

/// Encoded length of one postcard unsigned varint.
const fn varint_len(mut value: usize) -> usize {
    let mut len = 1;
    while value >= 0x80 {
        value >>= 7;
        len += 1;
    }
    len
}

// PKR-13: the `pkg.get` ok response (variant tag, list length, bytes) of a
// largest package fits one frame.
const _: () = assert!(1 + varint_len(MAX_PACKAGE_BYTES) + MAX_PACKAGE_BYTES <= MAX_FRAME_LEN);

// PKR-14: a largest `pkg.inventory` request fits one frame; each id is a
// one-byte length and 64 characters.
const _: () = assert!(
    varint_len(PKG_MAX_INVENTORY) + PKG_MAX_INVENTORY * (1 + PACKAGE_ID_LEN) <= MAX_FRAME_LEN
);

// PP-39: the cache holds at least one largest package.
const _: () = assert!(PKG_MAX_CACHE_BYTES >= MAX_PACKAGE_BYTES);

// PP-40: the cache holds at least one largest inventory.
const _: () = assert!(PKG_MAX_CACHED_PACKAGES >= PKG_MAX_INVENTORY);

/// Independent mirror of the PP-32 record, used to craft raw bytes that
/// bypass [`Manifest::try_new`].
#[derive(Clone, Serialize)]
struct RawPackage {
    id: String,
    version: String,
    api: String,
    instance_mode: u32,
    runner_kind: u32,
    extensions: Vec<String>,
    runner: Option<Vec<u8>>,
    viewer: Vec<u8>,
}

impl RawPackage {
    fn valid() -> Self {
        Self {
            id: "dev.lattice.example".to_owned(),
            version: "0.1.0".to_owned(),
            api: "lattice:app@1.0.0".to_owned(),
            instance_mode: 2,
            runner_kind: 0,
            extensions: vec!["workerpanel".to_owned()],
            runner: Some(b"\0asm".to_vec()),
            viewer: b"\0asm\x01".to_vec(),
        }
    }

    fn bytes(&self) -> Vec<u8> {
        postcard::to_allocvec(self).expect("in-memory serialization")
    }
}

const GOLDEN_BYTES: &[u8] = b"\x13dev.lattice.example\x050.1.0\x11lattice:app@1.0.0\x02\x00\x01\x0bworkerpanel\x01\x04\0asm\x05\0asm\x01";
const GOLDEN_ID: &str = "ea1ee3be09352e893f23f9b523fd3c12927ffa7712f52d005c62a6b576470d3b";

fn manifest(version: &str) -> Manifest {
    Manifest::try_new(
        "dev.lattice.example".to_owned(),
        version,
        "lattice:app@1.0.0",
        InstanceMode::Worker,
        Runner::Wasm,
        vec!["workerpanel".to_owned()],
    )
    .expect("valid manifest")
}

#[test]
fn golden_canonical_bytes_and_id_are_pinned() {
    let package = Package::try_new(
        manifest("0.1.0"),
        Some(b"\0asm".to_vec()),
        b"\0asm\x01".to_vec(),
    )
    .expect("valid package");
    assert_eq!(package.encode(), GOLDEN_BYTES, "case=encode");
    assert_eq!(RawPackage::valid().bytes(), GOLDEN_BYTES, "case=mirror");
    assert_eq!(package.id().to_string(), GOLDEN_ID, "case=id");
    assert_eq!(Package::decode(GOLDEN_BYTES), Ok(package), "case=decode");
}

/// One MF validation-table row: name, raw-record mutation, expected error.
type MfCase = (&'static str, fn(&mut RawPackage), PackageError);

/// The MF validation-table rows one record can fail. Field set, capability
/// sections, and the IM-2 default are TOML build-step checks (MF-1, MF-13,
/// MF-15); the mode-change row (PP-6) is a worker-cache check.
const MF_CASES: &[MfCase] = &[
    (
        "id-malformed",
        |r| r.id = "Dev.example".to_owned(),
        PackageError::InvalidAppId,
    ),
    (
        "id-empty-segment",
        |r| r.id = "dev..x".to_owned(),
        PackageError::InvalidAppId,
    ),
    (
        "id-over-bound",
        |r| r.id = "a".repeat(129),
        PackageError::InvalidAppId,
    ),
    (
        "version-not-semver",
        |r| r.version = "1.0".to_owned(),
        PackageError::InvalidVersion,
    ),
    (
        "version-leading-zero",
        |r| r.version = "01.0.0".to_owned(),
        PackageError::InvalidVersion,
    ),
    (
        "api-malformed",
        |r| r.api = "lattice:app@1".to_owned(),
        PackageError::InvalidApi,
    ),
    (
        "api-other-package",
        |r| r.api = "lattice:other@1.0.0".to_owned(),
        PackageError::InvalidApi,
    ),
    (
        "api-out-of-range",
        |r| r.api = "lattice:app@2.0.0".to_owned(),
        PackageError::UnsupportedApi,
    ),
    (
        "scoped-mode-no-runner",
        |r| {
            r.runner_kind = 1;
            r.runner = None;
            r.extensions.clear();
        },
        PackageError::ScopedModeWithoutRunner,
    ),
    (
        "runner-missing",
        |r| r.runner = None,
        PackageError::RunnerMismatch,
    ),
    (
        "runner-unexpected",
        |r| {
            r.instance_mode = 0;
            r.runner_kind = 1;
            r.extensions.clear();
        },
        PackageError::RunnerMismatch,
    ),
    (
        "extension-unknown",
        |r| r.extensions = vec!["sidebar".to_owned()],
        PackageError::UnknownExtensionPoint,
    ),
    (
        "extension-unsorted",
        |r| r.extensions = vec!["workerpanel".to_owned(), "tools".to_owned()],
        PackageError::UnsortedExtensions,
    ),
    (
        "extension-duplicate",
        |r| r.extensions = vec!["tools".to_owned(), "tools".to_owned()],
        PackageError::DuplicateExtension,
    ),
    (
        "extensions-without-runner",
        |r| {
            r.instance_mode = 0;
            r.runner_kind = 1;
            r.runner = None;
        },
        PackageError::ExtensionsWithoutRunner,
    ),
];

#[test]
fn mf_checks_fail_in_table_order() {
    let cases: [MfCase; 2] = [
        (
            "runner-module-before-extension-point",
            |r| {
                r.runner = None;
                r.extensions = vec!["sidebar".to_owned()];
            },
            PackageError::RunnerMismatch,
        ),
        (
            "order-before-duplicate",
            |r| r.extensions = ["tools", "tools", "statusbar"].map(str::to_owned).to_vec(),
            PackageError::UnsortedExtensions,
        ),
    ];
    for (name, mutate, want) in cases {
        let mut raw = RawPackage::valid();
        mutate(&mut raw);
        assert_eq!(Package::decode(&raw.bytes()), Err(want), "case={name}");
    }
}

#[test]
fn mf_validation_table_rejects_each_row() {
    for &(name, mutate, want) in MF_CASES {
        let mut raw = RawPackage::valid();
        mutate(&mut raw);
        assert_eq!(Package::decode(&raw.bytes()), Err(want), "case={name}");
    }
}

#[test]
fn non_canonical_bytes_are_rejected() {
    let mut trailing = GOLDEN_BYTES.to_vec();
    trailing.push(0);
    let mut long_varint = vec![0x93, 0x00];
    long_varint.extend_from_slice(&GOLDEN_BYTES[1..]);
    let cases: [(&str, Vec<u8>, PackageError); 5] = [
        ("trailing-byte", trailing, PackageError::NonCanonical),
        (
            "non-minimal-varint",
            long_varint,
            PackageError::NonCanonical,
        ),
        (
            "truncated",
            GOLDEN_BYTES[..GOLDEN_BYTES.len() - 1].to_vec(),
            PackageError::Malformed,
        ),
        ("empty", Vec::new(), PackageError::Malformed),
        (
            "unknown-mode-variant",
            mode_byte(3),
            PackageError::Malformed,
        ),
    ];
    for (name, bytes, want) in cases {
        assert_eq!(Package::decode(&bytes), Err(want), "case={name}");
    }
}

fn mode_byte(value: u8) -> Vec<u8> {
    let mut bytes = GOLDEN_BYTES.to_vec();
    let mode_at = 1 + 19 + 1 + 5 + 1 + 17;
    bytes[mode_at] = value;
    bytes
}

#[test]
fn instance_mode_and_runner_encode_with_mf9_and_mf10_indices() {
    for (name, mode, runner, want_mode, want_runner) in [
        ("pane", 0_u32, 1_u32, InstanceMode::Pane, Runner::None),
        ("project", 1, 0, InstanceMode::Project, Runner::Wasm),
        ("worker", 2, 0, InstanceMode::Worker, Runner::Wasm),
    ] {
        let mut raw = RawPackage::valid();
        raw.instance_mode = mode;
        raw.runner_kind = runner;
        if runner == 1 {
            raw.runner = None;
            raw.extensions.clear();
        }
        let package = Package::decode(&raw.bytes()).expect("valid");
        assert_eq!(package.manifest().instance_mode(), want_mode, "case={name}");
        assert_eq!(package.manifest().runner(), want_runner, "case={name}");
    }
}

#[test]
fn package_over_max_package_bytes_is_invalid() {
    let at_bound = vec![0_u8; MAX_PACKAGE_BYTES + 1];
    assert_eq!(
        Package::decode(&at_bound),
        Err(PackageError::TooLarge),
        "case=decode"
    );
    let viewer = vec![0_u8; MAX_PACKAGE_BYTES];
    assert_eq!(
        Package::try_new(manifest("0.1.0"), Some(Vec::new()), viewer),
        Err(PackageError::TooLarge),
        "case=try_new"
    );
}

#[test]
fn largest_package_is_accepted() {
    let base = Package::try_new(manifest("0.1.0"), Some(Vec::new()), Vec::new())
        .expect("valid")
        .encode()
        .len();
    // Three bytes of viewer length varint replace the one-byte empty length.
    let viewer = vec![7_u8; MAX_PACKAGE_BYTES - base - 2];
    let package = Package::try_new(manifest("0.1.0"), Some(Vec::new()), viewer).expect("fits");
    let bytes = package.encode();
    assert_eq!(bytes.len(), MAX_PACKAGE_BYTES, "case=exact-bound");
    assert_eq!(Package::decode(&bytes), Ok(package), "case=decode");
}

#[test]
fn decode_verified_checks_the_hash_first() {
    let id = PackageId::of_bytes(GOLDEN_BYTES);
    assert!(
        Package::decode_verified(GOLDEN_BYTES, &id).is_ok(),
        "case=match"
    );
    let other = PackageId::of_bytes(b"other");
    assert_eq!(
        Package::decode_verified(GOLDEN_BYTES, &other),
        Err(PackageError::HashMismatch),
        "case=mismatch"
    );
}

#[test]
fn package_id_text_is_64_lowercase_hex() {
    let id = PackageId::of_bytes(GOLDEN_BYTES);
    let text = id.to_string();
    assert_eq!(text.len(), PACKAGE_ID_LEN, "case=len");
    assert_eq!(PackageId::parse(&text), Ok(id), "case=roundtrip");
    for (name, bad) in [
        ("uppercase", text.to_uppercase()),
        ("short", text[1..].to_owned()),
        ("long", format!("{text}0")),
        ("non-hex", "g".repeat(64)),
        ("non-ascii", format!("{}\u{e9}", &text[2..])),
    ] {
        assert_eq!(
            PackageId::parse(&bad),
            Err(PackageError::InvalidPackageId),
            "case={name}"
        );
    }
}

#[test]
fn wr4_api_acceptance_is_the_1_x_range() {
    for (name, api, want) in [
        (
            "below",
            "lattice:app@0.9.9",
            Err(PackageError::UnsupportedApi),
        ),
        ("minimum", "lattice:app@1.0.0", Ok(())),
        ("minor", "lattice:app@1.7.3", Ok(())),
        (
            "prerelease-of-minimum",
            "lattice:app@1.0.0-rc.1",
            Err(PackageError::UnsupportedApi),
        ),
        (
            "first-rejected",
            "lattice:app@2.0.0",
            Err(PackageError::UnsupportedApi),
        ),
        ("build-metadata", "lattice:app@1.0.0+abc", Ok(())),
        (
            "mf20-prerelease-in-range",
            "lattice:app@1.1.0-beta",
            Err(PackageError::UnsupportedApi),
        ),
        (
            "mf20-prerelease-of-first-rejected",
            "lattice:app@2.0.0-rc.1",
            Err(PackageError::UnsupportedApi),
        ),
    ] {
        let got = Manifest::try_new(
            "x".to_owned(),
            "1.0.0",
            api,
            InstanceMode::Pane,
            Runner::Wasm,
            Vec::new(),
        )
        .map(|_| ());
        assert_eq!(got, want, "case={name}");
    }
}

fn candidate(version: &str) -> (Manifest, PackageId) {
    let package = Package::try_new(manifest(version), Some(Vec::new()), Vec::new()).expect("valid");
    (package.manifest().clone(), package.id())
}

#[test]
fn higher_version_wins() {
    let (old, old_id) = candidate("1.2.0");
    let (new, new_id) = candidate("1.10.0");
    for (name, order) in [
        ("new-last", [(old_id, &old), (new_id, &new)]),
        ("new-first", [(new_id, &new), (old_id, &old)]),
    ] {
        assert_eq!(
            select(order).get("dev.lattice.example"),
            Some(&new_id),
            "case={name}"
        );
    }
}

#[test]
fn release_beats_its_prerelease() {
    let (pre, pre_id) = candidate("1.0.0-rc.1");
    let (rel, rel_id) = candidate("1.0.0");
    assert_eq!(
        select([(rel_id, &rel), (pre_id, &pre)]).get("dev.lattice.example"),
        Some(&rel_id)
    );
}

#[test]
fn equal_versions_pick_the_greater_package_id() {
    let (a, a_id) = candidate("1.0.0+a");
    let (b, b_id) = candidate("1.0.0+b");
    let want = a_id.max(b_id);
    assert_eq!(
        a_id.to_string().max(b_id.to_string()),
        want.to_string(),
        "case=lexicographic"
    );
    for (name, order) in [
        ("ab", [(a_id, &a), (b_id, &b)]),
        ("ba", [(b_id, &b), (a_id, &a)]),
    ] {
        assert_eq!(
            select(order).get("dev.lattice.example"),
            Some(&want),
            "case={name}"
        );
    }
}

#[test]
fn selection_is_per_application_id() {
    let (one, one_id) = candidate("1.0.0");
    let other = Manifest::try_new(
        "dev.other".to_owned(),
        "0.0.1",
        "lattice:app@1.0.0",
        InstanceMode::Pane,
        Runner::None,
        Vec::new(),
    )
    .expect("valid");
    let other_id = PackageId::of_bytes(b"other");
    let selected = select([(one_id, &one), (other_id, &other)]);
    assert_eq!(selected.len(), 2);
    assert_eq!(selected.get("dev.other"), Some(&other_id));
    assert!(select(std::iter::empty()).is_empty(), "case=empty");
}

#[test]
fn manifest_accessors_report_the_canonical_fields() {
    let manifest = Manifest::try_new(
        "dev.lattice.example".to_owned(),
        "1.2.3-rc.1+b7",
        "lattice:app@1.4.0",
        InstanceMode::Project,
        Runner::Wasm,
        vec!["statusbar".to_owned(), "tools".to_owned()],
    )
    .expect("valid");
    assert_eq!(manifest.id(), "dev.lattice.example");
    assert_eq!(manifest.version().to_string(), "1.2.3-rc.1+b7");
    assert_eq!(manifest.api_version().to_string(), "1.4.0");
    assert_eq!(manifest.api(), "lattice:app@1.4.0");
    assert_eq!(manifest.instance_mode().as_str(), "project");
    assert_eq!(manifest.extension_points(), ["statusbar", "tools"]);
    let modes = [
        InstanceMode::Pane,
        InstanceMode::Project,
        InstanceMode::Worker,
    ];
    assert_eq!(
        modes.map(InstanceMode::as_str),
        lattice_workspace::INSTANCE_MODES
    );
    let mut sorted = EXTENSION_POINTS;
    sorted.sort_unstable();
    assert_eq!(sorted, EXTENSION_POINTS, "case=points-sorted");
}

#[test]
fn error_codes_are_stable_and_distinct() {
    let errors = [
        PackageError::TooLarge,
        PackageError::Malformed,
        PackageError::NonCanonical,
        PackageError::HashMismatch,
        PackageError::InvalidPackageId,
        PackageError::InvalidAppId,
        PackageError::InvalidVersion,
        PackageError::InvalidApi,
        PackageError::UnsupportedApi,
        PackageError::ScopedModeWithoutRunner,
        PackageError::RunnerMismatch,
        PackageError::UnknownExtensionPoint,
        PackageError::UnsortedExtensions,
        PackageError::DuplicateExtension,
        PackageError::ExtensionsWithoutRunner,
    ];
    let codes: std::collections::BTreeSet<&str> = errors.iter().map(|error| error.code()).collect();
    assert_eq!(codes.len(), errors.len(), "case=distinct");
    assert!(
        codes.iter().all(|code| code.starts_with("package.")),
        "case=prefix"
    );
}
