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
        PackageError::SettingsSnapshotTooLarge,
    ];
    let codes: std::collections::BTreeSet<&str> = errors.iter().map(|error| error.code()).collect();
    assert_eq!(codes.len(), errors.len(), "case=distinct");
    assert!(
        codes.iter().all(|code| code.starts_with("package.")),
        "case=prefix"
    );
}

mod v1_1 {
    use std::collections::BTreeMap;

    use serde::Serialize;

    use crate::{
        InstanceMode, Manifest, Package, PackageError, Runner, SettingDecl, SettingScope,
        SettingType, SettingValue, SpawnTemplate,
    };

    fn raw_spawn(name: &str, argv: Vec<String>, env: Vec<String>) -> SpawnTemplate {
        SpawnTemplate::unchecked(name.to_owned(), argv, env)
    }

    fn spawn(name: &str) -> SpawnTemplate {
        SpawnTemplate::try_new(
            name.to_owned(),
            vec!["sh".to_owned(), "-l".to_owned()],
            vec!["LANG=C".to_owned(), "PATH=/bin".to_owned()],
        )
        .expect("valid spawn template")
    }

    #[derive(Clone)]
    struct SettingBuilder {
        name: String,
        ty: SettingType,
        default: SettingValue,
        scope: SettingScope,
        title: String,
        description: String,
        min: Option<i64>,
        max: Option<i64>,
        values: Vec<String>,
        pattern: Option<String>,
        optional: bool,
    }

    impl SettingBuilder {
        fn new(name: &str) -> Self {
            Self {
                name: name.to_owned(),
                ty: SettingType::Int,
                default: SettingValue::Int(13),
                scope: SettingScope::User,
                title: "Font size".to_owned(),
                description: "Terminal font size".to_owned(),
                min: Some(8),
                max: Some(32),
                values: Vec::new(),
                pattern: None,
                optional: false,
            }
        }

        fn build(&self) -> SettingDecl {
            SettingDecl::unchecked(
                self.name.clone(),
                self.ty,
                self.default.clone(),
                self.scope,
                self.title.clone(),
                self.description.clone(),
                self.min,
                self.max,
                self.values.clone(),
                self.pattern.clone(),
                self.optional,
            )
        }
    }

    fn setting(name: &str) -> SettingDecl {
        SettingBuilder::new(name).build()
    }

    fn manifest(
        spawn: Vec<SpawnTemplate>,
        settings: Vec<SettingDecl>,
        queries: Vec<String>,
    ) -> Result<Manifest, PackageError> {
        Manifest::try_new_with_capabilities(
            "dev.lattice.example".to_owned(),
            "0.1.0",
            "lattice:app@1.1.0",
            InstanceMode::Worker,
            Runner::Wasm,
            Vec::new(),
            spawn,
            settings,
            queries,
        )
    }

    #[expect(dead_code, reason = "mirror keeps all canonical variant slots")]
    #[derive(Serialize)]
    enum RawValue {
        Bool(bool),
        Int(i64),
        Text(String),
        List(Vec<String>),
        Map(BTreeMap<String, String>),
        Unset,
    }

    #[derive(Serialize)]
    pub(super) struct RawSetting {
        name: String,
        ty: u8,
        default: RawValue,
        scope: u8,
        title: String,
        description: String,
        min: Option<i64>,
        max: Option<i64>,
        values: Vec<String>,
        pattern: Option<String>,
        optional: bool,
    }

    #[derive(Serialize)]
    pub(super) struct RawSpawn {
        name: String,
        argv: Vec<String>,
        env: Vec<String>,
    }

    #[derive(Serialize)]
    struct RawManifestV11 {
        id: String,
        version: String,
        api: String,
        instance_mode: u8,
        runner_kind: u8,
        extensions: Vec<String>,
        spawn: Vec<RawSpawn>,
        settings: Vec<RawSetting>,
        queries: Vec<String>,
    }

    #[derive(Serialize)]
    struct RawPackageV11 {
        manifest: RawManifestV11,
        runner: Option<Vec<u8>>,
        viewer: Vec<u8>,
    }

    #[test]
    fn v1_1_manifest_roundtrips_and_matches_independent_layout_mirror() {
        let spawns = vec![spawn("shell")];
        let settings = vec![setting("font_size")];
        let queries = vec!["history".to_owned()];
        let manifest = manifest(spawns.clone(), settings.clone(), queries.clone()).expect("valid");
        assert_eq!(manifest.spawn(), spawns.as_slice());
        assert_eq!(manifest.spawn_templates(), spawns.as_slice());
        assert_eq!(manifest.settings(), settings.as_slice());
        assert_eq!(manifest.queries(), queries.as_slice());
        assert!(manifest.uses_v1_1_layout());
        let package = Package::try_new(manifest, Some(b"runner".to_vec()), b"viewer".to_vec())
            .expect("valid package");
        let bytes = package.encode();
        let mirror = RawPackageV11 {
            manifest: RawManifestV11 {
                id: "dev.lattice.example".to_owned(),
                version: "0.1.0".to_owned(),
                api: "lattice:app@1.1.0".to_owned(),
                instance_mode: 2,
                runner_kind: 0,
                extensions: Vec::new(),
                spawn: vec![RawSpawn {
                    name: "shell".to_owned(),
                    argv: vec!["sh".to_owned(), "-l".to_owned()],
                    env: vec!["LANG=C".to_owned(), "PATH=/bin".to_owned()],
                }],
                settings: vec![RawSetting {
                    name: "font_size".to_owned(),
                    ty: 1,
                    default: RawValue::Int(13),
                    scope: 1,
                    title: "Font size".to_owned(),
                    description: "Terminal font size".to_owned(),
                    min: Some(8),
                    max: Some(32),
                    values: Vec::new(),
                    pattern: None,
                    optional: false,
                }],
                queries,
            },
            runner: Some(b"runner".to_vec()),
            viewer: b"viewer".to_vec(),
        };
        let mirror_bytes = postcard::to_allocvec(&mirror).expect("mirror encodes");
        assert_eq!(bytes, mirror_bytes, "case=canonical-layout");
        assert_eq!(Package::decode(&bytes), Ok(package.clone()), "case=decode");
        assert!(!bytes.is_empty());
    }

    #[test]
    fn v1_1_layout_is_selected_by_api_version_and_1_0_rejects_capabilities() {
        let one_0 = Manifest::try_new_with_capabilities(
            "dev.lattice.example".to_owned(),
            "0.1.0",
            "lattice:app@1.0.0",
            InstanceMode::Pane,
            Runner::Wasm,
            Vec::new(),
            vec![spawn("shell")],
            Vec::new(),
            Vec::new(),
        );
        assert_eq!(one_0, Err(PackageError::CapabilitySection));
        let empty_1_1 = manifest(Vec::new(), Vec::new(), Vec::new()).expect("valid");
        let package = Package::try_new(empty_1_1, Some(Vec::new()), Vec::new()).expect("valid");
        let decoded = Package::decode(&package.encode()).expect("decodes");
        assert!(decoded.manifest().uses_v1_1_layout());
        assert!(decoded.manifest().spawn().is_empty());
    }

    #[expect(
        clippy::too_many_lines,
        reason = "table-driven PR-41 through PR-43 cases read best together"
    )]
    #[test]
    fn v1_1_spawn_templates_enforce_pr_41_to_pr_43() {
        let argv = || vec!["sh".to_owned(), "-l".to_owned()];
        let env = || vec!["LANG=C".to_owned(), "PATH=/bin".to_owned()];
        let cases = [
            (
                "uppercase-name",
                raw_spawn("Shell", argv(), env()),
                PackageError::InvalidSpawnTemplate,
            ),
            (
                "digit-name",
                raw_spawn("1shell", argv(), env()),
                PackageError::InvalidSpawnTemplate,
            ),
            (
                "long-name",
                raw_spawn(&"a".repeat(65), argv(), env()),
                PackageError::InvalidSpawnTemplate,
            ),
            (
                "empty-argv",
                raw_spawn("shell", Vec::new(), env()),
                PackageError::InvalidSpawnTemplate,
            ),
            (
                "many-args",
                raw_spawn("shell", vec!["a".to_owned(); 65], env()),
                PackageError::InvalidSpawnTemplate,
            ),
            (
                "long-arg",
                raw_spawn("shell", vec!["a".repeat(4097)], env()),
                PackageError::InvalidSpawnTemplate,
            ),
            (
                "port-hole",
                raw_spawn(
                    "shell",
                    vec!["--port".to_owned(), "{port.web}".to_owned()],
                    env(),
                ),
                PackageError::InvalidSpawnTemplate,
            ),
            (
                "env-no-equals",
                raw_spawn("shell", argv(), vec!["NOEQUALS".to_owned()]),
                PackageError::InvalidSpawnEnv,
            ),
            (
                "env-bad-name",
                raw_spawn("shell", argv(), vec!["9BAD=x".to_owned()]),
                PackageError::InvalidSpawnEnv,
            ),
            (
                "env-reserved-shell",
                raw_spawn("shell", argv(), vec!["SHELL=/bin/zsh".to_owned()]),
                PackageError::InvalidSpawnEnv,
            ),
            (
                "env-reserved-term",
                raw_spawn("shell", argv(), vec!["TERM=x".to_owned()]),
                PackageError::InvalidSpawnEnv,
            ),
            (
                "env-reserved-lattice",
                raw_spawn("shell", argv(), vec!["LATTICE_X=1".to_owned()]),
                PackageError::InvalidSpawnEnv,
            ),
            (
                "env-unsorted",
                raw_spawn("shell", argv(), vec!["B=1".to_owned(), "A=2".to_owned()]),
                PackageError::InvalidSpawnEnv,
            ),
            (
                "env-duplicate",
                raw_spawn("shell", argv(), vec!["A=1".to_owned(), "A=2".to_owned()]),
                PackageError::InvalidSpawnEnv,
            ),
            (
                "env-too-long",
                raw_spawn("shell", argv(), vec![format!("A={}", "x".repeat(4096))]),
                PackageError::InvalidSpawnEnv,
            ),
        ];
        for (name, template, want) in cases {
            assert_eq!(
                manifest(vec![template], Vec::new(), Vec::new()),
                Err(want),
                "case={name}"
            );
        }
        assert_eq!(
            manifest(vec![spawn("zeta"), spawn("alpha")], Vec::new(), Vec::new()),
            Err(PackageError::UnsortedSpawnTemplates)
        );
        assert_eq!(
            manifest(vec![spawn("shell"), spawn("shell")], Vec::new(), Vec::new()),
            Err(PackageError::DuplicateSpawnTemplate)
        );
        let many = (0..17).map(|i| spawn(&format!("t{i}"))).collect();
        assert_eq!(
            manifest(many, Vec::new(), Vec::new()),
            Err(PackageError::InvalidSpawnTemplate)
        );
    }

    #[expect(
        clippy::too_many_lines,
        reason = "table-driven ST-28 through ST-33 cases read best together"
    )]
    #[test]
    fn v1_1_settings_enforce_schema_and_default_rules() {
        let mut cases: Vec<(&str, SettingDecl, PackageError)> = Vec::new();
        cases.push((
            "dotted-name",
            setting("bad.name"),
            PackageError::InvalidSettingSchema,
        ));
        cases.push((
            "uppercase-name",
            setting("Font"),
            PackageError::InvalidSettingSchema,
        ));
        let mut builder = SettingBuilder::new("x");
        builder.title = "t".repeat(1025);
        cases.push((
            "long-title",
            builder.build(),
            PackageError::InvalidSettingSchema,
        ));
        builder = SettingBuilder::new("x");
        builder.description = "t".repeat(1025);
        cases.push((
            "long-description",
            builder.build(),
            PackageError::InvalidSettingSchema,
        ));
        builder = SettingBuilder::new("x");
        builder.values = vec!["a".to_owned(); 65];
        cases.push((
            "many-values",
            builder.build(),
            PackageError::InvalidSettingSchema,
        ));
        builder = SettingBuilder::new("x");
        builder.scope = SettingScope::Worker;
        cases.push((
            "worker-scope",
            builder.build(),
            PackageError::SettingScopeNotAllowed,
        ));
        builder = SettingBuilder::new("x");
        builder.min = Some(20);
        builder.max = Some(10);
        cases.push((
            "min-over-max",
            builder.build(),
            PackageError::InvalidSettingSchema,
        ));
        builder = SettingBuilder::new("x");
        builder.default = SettingValue::Int(99);
        cases.push((
            "default-out-of-range",
            builder.build(),
            PackageError::InvalidSettingDefault,
        ));
        builder = SettingBuilder::new("x");
        builder.default = SettingValue::Unset;
        cases.push((
            "unset-not-optional",
            builder.build(),
            PackageError::InvalidSettingDefault,
        ));
        builder = SettingBuilder::new("x");
        builder.ty = SettingType::Bool;
        builder.min = Some(1);
        builder.default = SettingValue::Bool(true);
        cases.push((
            "bool-bounds",
            builder.build(),
            PackageError::InvalidSettingSchema,
        ));
        builder = SettingBuilder::new("x");
        builder.ty = SettingType::Enum;
        builder.min = None;
        builder.max = None;
        cases.push((
            "empty-enum",
            builder.build(),
            PackageError::InvalidSettingSchema,
        ));
        builder = SettingBuilder::new("x");
        builder.ty = SettingType::Enum;
        builder.min = None;
        builder.max = None;
        builder.values = vec!["a".to_owned()];
        builder.default = SettingValue::Text("b".to_owned());
        cases.push((
            "enum-default",
            builder.build(),
            PackageError::InvalidSettingDefault,
        ));
        builder = SettingBuilder::new("x");
        builder.ty = SettingType::String;
        builder.min = None;
        builder.max = None;
        builder.pattern = Some("^[a-z]+$".to_owned());
        builder.default = SettingValue::Text("ABC".to_owned());
        cases.push((
            "pattern-mismatch",
            builder.build(),
            PackageError::InvalidSettingDefault,
        ));
        builder = SettingBuilder::new("x");
        builder.ty = SettingType::String;
        builder.min = None;
        builder.max = None;
        builder.pattern = Some("(?=a)".to_owned());
        builder.default = SettingValue::Text("a".to_owned());
        cases.push((
            "invalid-pattern",
            builder.build(),
            PackageError::InvalidSettingSchema,
        ));
        builder = SettingBuilder::new("x");
        builder.ty = SettingType::ListString;
        builder.min = None;
        builder.max = None;
        builder.default = SettingValue::List(vec!["a".to_owned()]);
        assert!(manifest(Vec::new(), vec![builder.build()], Vec::new()).is_ok());
        builder.default = SettingValue::Bool(true);
        cases.push((
            "list-default-type",
            builder.build(),
            PackageError::InvalidSettingDefault,
        ));
        for (name, decl, want) in cases {
            assert_eq!(
                manifest(Vec::new(), vec![decl], Vec::new()),
                Err(want),
                "case={name}"
            );
        }
        assert_eq!(
            manifest(
                Vec::new(),
                vec![setting("zeta"), setting("alpha")],
                Vec::new()
            ),
            Err(PackageError::UnsortedSettings)
        );
        assert_eq!(
            manifest(
                Vec::new(),
                vec![setting("font"), setting("font")],
                Vec::new()
            ),
            Err(PackageError::DuplicateSetting)
        );
        let mut unset = SettingBuilder::new("font");
        unset.optional = true;
        unset.default = SettingValue::Unset;
        assert!(manifest(Vec::new(), vec![unset.build()], Vec::new()).is_ok());
        let mut text = SettingBuilder::new("font");
        text.ty = SettingType::String;
        text.min = None;
        text.max = None;
        text.pattern = Some("^[a-z]+$".to_owned());
        text.default = SettingValue::Text("mono".to_owned());
        assert!(manifest(Vec::new(), vec![text.build()], Vec::new()).is_ok());
    }

    #[test]
    fn pattern_dialect_is_consistent_and_rejects_unsupported_syntax() {
        let valid = [
            ("digits", r"^\d+$", "123", true),
            ("digits-reject-letters", r"^\d+$", "ddd", false),
            ("word", r"^\w+$", "a_1", true),
            ("word-reject-punct", r"^\w+$", "!", false),
            ("space", r"^\s+$", " 	", true),
            ("class", r"^[a-z0-9_-]+$", "a-b_1", true),
            ("class-negated", r"^[^0-9]+$", "abc", true),
            ("class-negated-reject", r"^[^0-9]+$", "a1", false),
            ("alternation", r"^(cat|dog)$", "dog", true),
            ("group-repeat", r"^(ab)+$", "abab", true),
            ("star", r"^a*b$", "aaab", true),
            ("optional", r"^ab?c$", "ac", true),
            ("special-escape", r"^a\.b$", "a.b", true),
            ("dash-escape", r"^\-$", "-", true),
            ("dash-dot-escape", r"^a\-\.b$", "a-.b", true),
            ("whole-value", r"^[a-z]+$", "abc1", false),
        ];
        for (name, pattern, value, want) in valid {
            assert!(crate::pattern::is_valid(pattern), "valid case={name}");
            assert_eq!(crate::pattern::matches(pattern, value), want, "case={name}");
        }
        for pattern in ["(?=a)", r"\1", "a*?", "a{2}", "a^b", "[", "*a", "a]", "(a"] {
            assert!(
                !crate::pattern::is_valid(pattern),
                "invalid pattern={pattern}"
            );
        }
    }

    #[test]
    fn pattern_bounds_reject_overlong_and_deep_patterns() {
        use crate::{MAX_PATTERN_BYTES, MAX_PATTERN_DEPTH};
        let overlong = "a".repeat(MAX_PATTERN_BYTES + 1);
        assert!(!crate::pattern::is_valid(&overlong), "case=overlong");
        let deep = format!(
            "{}a{}",
            "(".repeat(MAX_PATTERN_DEPTH + 1),
            ")".repeat(MAX_PATTERN_DEPTH + 1)
        );
        assert!(!crate::pattern::is_valid(&deep), "case=too-deep");
        let within = format!(
            "{}a{}",
            "(".repeat(MAX_PATTERN_DEPTH),
            ")".repeat(MAX_PATTERN_DEPTH)
        );
        assert!(crate::pattern::is_valid(&within), "case=at-depth");
        assert!(!crate::pattern::matches(&deep, "a"), "case=deep-no-match");
    }

    #[test]
    fn v1_1_queries_enforce_mf_30() {
        for (name, query, want) in [
            ("bad-segment", "Bad".to_owned(), PackageError::InvalidQuery),
            ("dot", "a.b".to_owned(), PackageError::InvalidQuery),
            ("empty", String::new(), PackageError::InvalidQuery),
            ("long", "a".repeat(257), PackageError::InvalidQuery),
        ] {
            assert_eq!(
                manifest(Vec::new(), Vec::new(), vec![query]),
                Err(want),
                "case={name}"
            );
        }
        let many = (0..65).map(|i| format!("q{i}")).collect();
        assert_eq!(
            manifest(Vec::new(), Vec::new(), many),
            Err(PackageError::InvalidQuery)
        );
        assert_eq!(
            manifest(
                Vec::new(),
                Vec::new(),
                vec!["zeta".to_owned(), "alpha".to_owned()]
            ),
            Err(PackageError::UnsortedQueries)
        );
        assert_eq!(
            manifest(
                Vec::new(),
                Vec::new(),
                vec!["same".to_owned(), "same".to_owned()]
            ),
            Err(PackageError::DuplicateQuery)
        );
        assert!(manifest(Vec::new(), Vec::new(), vec!["alpha".to_owned()]).is_ok());
    }

    #[test]
    fn v1_1_noncanonical_bytes_reject() {
        let manifest = manifest(Vec::new(), Vec::new(), vec!["echo".to_owned()]).expect("valid");
        let package = Package::try_new(manifest, Some(Vec::new()), Vec::new()).expect("valid");
        let mut trailing = package.encode();
        trailing.push(0);
        assert_eq!(Package::decode(&trailing), Err(PackageError::NonCanonical));
        let truncated = &package.encode()[..package.encode().len() - 1];
        assert_eq!(Package::decode(truncated), Err(PackageError::Malformed));
    }

    #[test]
    fn v1_1_validators_accessors_are_reachable() {
        use crate::{
            validate_queries, validate_setting_order, validate_setting_rules, validate_settings,
            validate_spawn_order, validate_spawn_rules, validate_spawn_templates,
        };
        let spawns = vec![spawn("shell")];
        let settings = vec![setting("font_size")];
        let queries = vec!["echo".to_owned()];
        assert_eq!(validate_spawn_templates(&spawns), Ok(()));
        assert_eq!(validate_spawn_rules(&spawns), Ok(()));
        assert_eq!(validate_spawn_order(&spawns), Ok(()));
        assert_eq!(validate_settings(&settings), Ok(()));
        assert_eq!(validate_setting_rules(&settings), Ok(()));
        assert_eq!(validate_setting_order(&settings), Ok(()));
        assert_eq!(validate_queries(&queries), Ok(()));
        let decl = &settings[0];
        assert_eq!(decl.setting_type(), SettingType::Int);
        assert_eq!(decl.default_value(), &SettingValue::Int(13));
        assert_eq!(decl.setting_scope(), SettingScope::User);
        assert_eq!(decl.name(), "font_size");
        assert_eq!(decl.title(), "Font size");
        assert_eq!(decl.description(), "Terminal font size");
        assert_eq!(decl.min(), Some(8));
        assert_eq!(decl.max(), Some(32));
        assert!(decl.values().is_empty());
        assert_eq!(decl.pattern(), None);
        assert!(!decl.optional());
        assert_eq!(SettingType::Int.as_str(), "int");
        assert_eq!(SettingType::from_name("int"), Some(SettingType::Int));
        assert_eq!(SettingScope::User.as_str(), "user");
        assert_eq!(SettingScope::from_name("user"), Some(SettingScope::User));
        assert_eq!(spawns[0].name(), "shell");
        assert_eq!(spawns[0].argv(), ["sh", "-l"]);
        assert_eq!(spawns[0].env(), ["LANG=C", "PATH=/bin"]);
    }

    #[test]
    fn v1_1_bounds_are_positive_and_pinned() {
        use crate::{
            MAX_EFFECT_PAYLOAD_BYTES, MAX_MANIFEST_QUERIES, MAX_PROCESS_EVENT_BYTES, MAX_PTY_COLS,
            MAX_PTY_ROWS, MAX_QUERY_RESPONSE_BYTES, MAX_SETTING_NAME_BYTES, MAX_SETTING_TEXT_BYTES,
            MAX_SETTING_VALUES, MAX_SETTINGS_SNAPSHOT_BYTES, MAX_SPAWN_ARG_BYTES, MAX_SPAWN_ARGS,
            MAX_SPAWN_ENV_BYTES, MAX_SPAWN_ENV_VARS, MAX_SPAWN_NAME_BYTES, MAX_SPAWN_TEMPLATES,
            PROC_HOST_QUEUE_LEN, PROC_INPUT_QUEUE_MAX_BYTES, PROC_OUTPUT_CHUNK_MAX_BYTES,
            PROC_OUTPUT_TAIL_MAX_BYTES, PROC_SLOTS,
        };
        let values = [
            ("effect-payload", MAX_EFFECT_PAYLOAD_BYTES),
            ("manifest-queries", MAX_MANIFEST_QUERIES),
            ("process-event", MAX_PROCESS_EVENT_BYTES),
            ("pty", usize::from(MAX_PTY_COLS) + usize::from(MAX_PTY_ROWS)),
            ("query-response", MAX_QUERY_RESPONSE_BYTES),
            ("settings-snapshot", MAX_SETTINGS_SNAPSHOT_BYTES),
            ("setting-name", MAX_SETTING_NAME_BYTES),
            ("setting-text", MAX_SETTING_TEXT_BYTES),
            ("setting-values", MAX_SETTING_VALUES),
            ("spawn-args", MAX_SPAWN_ARGS),
            ("spawn-arg-bytes", MAX_SPAWN_ARG_BYTES),
            ("spawn-env-bytes", MAX_SPAWN_ENV_BYTES),
            ("spawn-env-vars", MAX_SPAWN_ENV_VARS),
            ("spawn-name", MAX_SPAWN_NAME_BYTES),
            ("spawn-templates", MAX_SPAWN_TEMPLATES),
            ("host-queue", PROC_HOST_QUEUE_LEN),
            ("input-queue", PROC_INPUT_QUEUE_MAX_BYTES),
            ("output-chunk", PROC_OUTPUT_CHUNK_MAX_BYTES),
            ("output-tail", PROC_OUTPUT_TAIL_MAX_BYTES),
            ("proc-slots", PROC_SLOTS),
        ];
        for (name, value) in values {
            assert!(value > 0, "case={name}");
        }
        assert_eq!(MAX_MANIFEST_QUERIES, 64, "case=manifest-queries");
        assert_eq!(PROC_SLOTS, 64, "case=proc-slots");
        assert_eq!(MAX_SPAWN_TEMPLATES, 16, "case=spawn-templates");
    }

    #[test]
    fn v1_1_new_error_codes_are_stable_and_distinct() {
        let errors = [
            PackageError::CapabilitySection,
            PackageError::InvalidSpawnTemplate,
            PackageError::InvalidSpawnEnv,
            PackageError::UnsortedSpawnTemplates,
            PackageError::DuplicateSpawnTemplate,
            PackageError::InvalidSettingSchema,
            PackageError::InvalidSettingDefault,
            PackageError::SettingScopeNotAllowed,
            PackageError::UnsortedSettings,
            PackageError::DuplicateSetting,
            PackageError::InvalidQuery,
            PackageError::UnsortedQueries,
            PackageError::DuplicateQuery,
        ];
        let codes: std::collections::BTreeSet<&str> =
            errors.iter().map(|error| error.code()).collect();
        assert_eq!(codes.len(), errors.len());
        assert!(codes.iter().all(|code| code.starts_with("package.")));
    }
}

mod v1_2 {
    use lattice_wasm_runtime::RelPath;
    use serde::Serialize;

    use crate::{
        CapabilityDecl, Manifest, Package, PackageError, ResourcePrefix, canonicalize_resource,
        validate_capability_order, validate_capability_rules,
    };
    use lattice_wasm_runtime::{AccessMode, CapabilityResource, ResourceLevel};

    fn manifest(capabilities: Vec<CapabilityDecl>) -> Result<Manifest, PackageError> {
        Manifest::try_new_with_declarations(
            "dev.lattice.example".to_owned(),
            "0.1.0",
            "lattice:app@1.2.0",
            crate::InstanceMode::Pane,
            crate::Runner::Wasm,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            capabilities,
        )
    }

    fn fs_read(resources: &[&str]) -> CapabilityDecl {
        CapabilityDecl::fs_read(resources.iter().map(|r| (*r).to_owned()).collect())
            .expect("valid fs-read declaration")
    }

    #[derive(Serialize)]
    struct RawCapability {
        name: String,
        resources: Vec<String>,
    }

    #[derive(Serialize)]
    struct RawManifestV12 {
        id: String,
        version: String,
        api: String,
        instance_mode: u8,
        runner_kind: u8,
        extensions: Vec<String>,
        spawn: Vec<super::v1_1::RawSpawn>,
        settings: Vec<super::v1_1::RawSetting>,
        queries: Vec<String>,
        capabilities: Vec<RawCapability>,
    }

    #[derive(Serialize)]
    struct RawPackageV12 {
        manifest: RawManifestV12,
        runner: Option<Vec<u8>>,
        viewer: Vec<u8>,
    }

    #[test]
    fn v1_2_manifest_roundtrips_and_matches_independent_layout_mirror() {
        let declarations = vec![fs_read(&["project:", "project:src"])];
        let manifest = manifest(declarations).expect("valid");
        assert!(manifest.uses_v1_1_layout());
        assert!(manifest.uses_v1_2_layout());
        assert_eq!(manifest.capabilities().len(), 1);
        assert_eq!(
            manifest.fs_read_resources(),
            Some(vec!["project:".to_owned(), "project:src".to_owned()])
        );
        let package = Package::try_new(manifest, Some(b"runner".to_vec()), b"viewer".to_vec())
            .expect("valid package");
        let bytes = package.encode();
        let mirror = RawPackageV12 {
            manifest: RawManifestV12 {
                id: "dev.lattice.example".to_owned(),
                version: "0.1.0".to_owned(),
                api: "lattice:app@1.2.0".to_owned(),
                instance_mode: 0,
                runner_kind: 0,
                extensions: Vec::new(),
                spawn: Vec::new(),
                settings: Vec::new(),
                queries: Vec::new(),
                capabilities: vec![RawCapability {
                    name: "fs-read".to_owned(),
                    resources: vec!["project:".to_owned(), "project:src".to_owned()],
                }],
            },
            runner: Some(b"runner".to_vec()),
            viewer: b"viewer".to_vec(),
        };
        let mirror_bytes = postcard::to_allocvec(&mirror).expect("mirror encodes");
        assert_eq!(bytes, mirror_bytes, "case=canonical-v1_2-layout");
        let decoded = Package::decode(&bytes).expect("decodes");
        assert_eq!(decoded, package, "case=roundtrip");
    }

    #[test]
    fn resources_canonicalize_sort_and_permit_only_segment_prefixes() {
        assert_eq!(canonicalize_resource("project:").expect("root"), "project:");
        assert_eq!(
            canonicalize_resource("project:/").expect("root slash"),
            "project:"
        );
        assert_eq!(
            canonicalize_resource("project:/src").expect("slash prefix"),
            "project:src"
        );
        for bad in ["", "project:..", "project:/../x", "other:", "project:a//b"] {
            assert_eq!(
                canonicalize_resource(bad),
                Err(PackageError::InvalidResource),
                "case={bad}"
            );
        }
        let root = ResourcePrefix::parse("project:").expect("root prefix");
        assert!(root.permits(&RelPath::try_new("").expect("root")));
        assert!(root.permits(&RelPath::try_new("anything/here").expect("path")));
        let src = ResourcePrefix::parse("project:src").expect("src prefix");
        assert!(src.permits(&RelPath::try_new("src").expect("path")));
        assert!(src.permits(&RelPath::try_new("src/main.rs").expect("path")));
        assert!(!src.permits(&RelPath::try_new("src2/main.rs").expect("path")));
        assert!(!src.permits(&RelPath::try_new("").expect("root")));
    }

    #[test]
    fn capability_rules_and_order_fail_closed() {
        let resource =
            CapabilityResource::try_new("fs", ResourceLevel::Project, "", AccessMode::ReadWrite)
                .expect("valid resource");
        let bad_cap = CapabilityDecl::try_new("fs-write".to_owned(), vec![resource]);
        assert_eq!(bad_cap, Err(PackageError::InvalidCapability));
        assert_eq!(
            CapabilityDecl::fs_read(Vec::new()),
            Err(PackageError::InvalidCapability)
        );
        assert_eq!(
            CapabilityDecl::fs_read(vec!["project:a/../b".to_owned()]),
            Err(PackageError::InvalidResource)
        );
        assert_eq!(
            CapabilityDecl::fs_read(vec!["project:/".to_owned()]),
            Err(PackageError::InvalidResource),
            "manifest record carries canonical resources only"
        );
        assert_eq!(validate_capability_rules(&[fs_read(&["project:"])]), Ok(()));
        assert_eq!(
            validate_capability_order(&[fs_read(&["project:b", "project:a"])]),
            Err(PackageError::UnsortedResources)
        );
        assert_eq!(
            validate_capability_order(&[fs_read(&["project:a", "project:a"])]),
            Err(PackageError::DuplicateResource)
        );
        assert_eq!(
            validate_capability_order(&[fs_read(&["project:"]), fs_read(&["project:"])]),
            Err(PackageError::DuplicateCapability)
        );
    }

    #[test]
    fn capabilities_are_rejected_before_api_1_2() {
        let error = Manifest::try_new_with_capabilities(
            "dev.lattice.example".to_owned(),
            "0.1.0",
            "lattice:app@1.1.0",
            crate::InstanceMode::Pane,
            crate::Runner::Wasm,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        assert!(error.is_ok());
        let error = Manifest::try_new_with_declarations(
            "dev.lattice.example".to_owned(),
            "0.1.0",
            "lattice:app@1.1.0",
            crate::InstanceMode::Pane,
            crate::Runner::Wasm,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            vec![fs_read(&["project:"])],
        );
        assert_eq!(error, Err(PackageError::CapabilitySection));
    }
}

mod v1_3 {
    use serde::Serialize;

    use crate::{
        CapabilityDecl, Manifest, Package, PackageError, validate_capability_order,
        validate_capability_rules_for_api,
    };
    use lattice_wasm_runtime::{AccessMode, CapabilityResource, ResourceLevel};

    fn resource(
        capability: &str,
        level: ResourceLevel,
        target: &str,
        access: AccessMode,
    ) -> CapabilityResource {
        CapabilityResource::try_new(capability, level, target.to_owned(), access)
            .expect("valid resource")
    }

    fn manifest(capabilities: Vec<CapabilityDecl>) -> Result<Manifest, PackageError> {
        Manifest::try_new_with_declarations(
            "dev.lattice.example".to_owned(),
            "0.1.0",
            "lattice:app@1.3.0",
            crate::InstanceMode::Project,
            crate::Runner::Wasm,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            capabilities,
        )
    }

    #[derive(Serialize)]
    struct RawResource {
        level: u8,
        target: String,
        access: u8,
    }

    #[derive(Serialize)]
    struct RawCapability {
        name: String,
        resources: Vec<RawResource>,
    }

    #[derive(Serialize)]
    struct RawManifestV13 {
        id: String,
        version: String,
        api: String,
        instance_mode: u8,
        runner_kind: u8,
        extensions: Vec<String>,
        spawn: Vec<super::v1_1::RawSpawn>,
        settings: Vec<super::v1_1::RawSetting>,
        queries: Vec<String>,
        capabilities: Vec<RawCapability>,
    }

    #[derive(Serialize)]
    struct RawPackageV13 {
        manifest: RawManifestV13,
        runner: Option<Vec<u8>>,
        viewer: Vec<u8>,
    }

    fn v1_3_mirror() -> RawPackageV13 {
        let resource = |level: u8, target: &str, access: u8| RawResource {
            level,
            target: target.to_owned(),
            access,
        };
        RawPackageV13 {
            manifest: RawManifestV13 {
                id: "dev.lattice.example".to_owned(),
                version: "0.1.0".to_owned(),
                api: "lattice:app@1.3.0".to_owned(),
                instance_mode: 1,
                runner_kind: 0,
                extensions: Vec::new(),
                spawn: Vec::new(),
                settings: Vec::new(),
                queries: Vec::new(),
                capabilities: vec![
                    RawCapability {
                        name: "fs".to_owned(),
                        resources: vec![resource(0, "src", 0), resource(1, "/var/data", 2)],
                    },
                    RawCapability {
                        name: "net".to_owned(),
                        resources: vec![resource(1, "127.0.0.1:443", 2)],
                    },
                ],
            },
            runner: Some(b"runner".to_vec()),
            viewer: b"viewer".to_vec(),
        }
    }

    #[test]
    fn v1_3_manifest_roundtrips_and_matches_independent_layout_mirror() {
        let fs = CapabilityDecl::fs(vec![
            resource("fs", ResourceLevel::Project, "src", AccessMode::Read),
            resource(
                "fs",
                ResourceLevel::Global,
                "/var/data",
                AccessMode::ReadWrite,
            ),
        ])
        .expect("valid fs");
        let net = CapabilityDecl::net(vec![resource(
            "net",
            ResourceLevel::Global,
            "127.0.0.1:443",
            AccessMode::ReadWrite,
        )])
        .expect("valid net");
        let manifest = manifest(vec![fs, net]).expect("valid manifest");
        assert!(manifest.uses_v1_3_layout());
        assert!(manifest.uses_v1_2_layout());
        let package = Package::try_new(manifest, Some(b"runner".to_vec()), b"viewer".to_vec())
            .expect("valid package");
        let bytes = package.encode();
        let mirror_bytes = postcard::to_allocvec(&v1_3_mirror()).expect("mirror encodes");
        assert_eq!(bytes, mirror_bytes, "case=canonical-v1_3-layout");
        let decoded = Package::decode(&bytes).expect("decodes");
        assert_eq!(decoded, package, "case=roundtrip");
    }

    #[test]
    fn v1_3_capability_rules_fail_closed() {
        let fs = CapabilityDecl::fs(vec![
            resource("fs", ResourceLevel::Project, "a", AccessMode::Read),
            resource("fs", ResourceLevel::Project, "b", AccessMode::Write),
        ])
        .expect("valid");
        assert_eq!(validate_capability_order(std::slice::from_ref(&fs)), Ok(()));
        assert_eq!(
            validate_capability_order(&[CapabilityDecl::fs(vec![
                resource("fs", ResourceLevel::Project, "b", AccessMode::Write),
                resource("fs", ResourceLevel::Project, "a", AccessMode::Read),
            ])
            .expect("valid")]),
            Err(PackageError::UnsortedResources)
        );
        assert_eq!(
            CapabilityDecl::fs(vec![
                resource("fs", ResourceLevel::Project, "a", AccessMode::Read),
                resource("fs", ResourceLevel::Project, "a", AccessMode::Read),
            ])
            .map(|decl| validate_capability_order(&[decl])),
            Ok(Err(PackageError::DuplicateResource))
        );
        assert_eq!(
            CapabilityResource::try_new(
                "fs",
                ResourceLevel::Global,
                "/".to_owned(),
                AccessMode::Read
            ),
            Err(lattice_wasm_runtime::WasmRuntimeError::InvalidCapabilityResource)
        );
        assert_eq!(
            CapabilityResource::try_new(
                "fs",
                ResourceLevel::Project,
                "../x".to_owned(),
                AccessMode::Read
            ),
            Err(lattice_wasm_runtime::WasmRuntimeError::InvalidCapabilityResource)
        );
        assert_eq!(
            CapabilityResource::try_new(
                "net",
                ResourceLevel::Global,
                "Example.COM:443".to_owned(),
                AccessMode::Read
            ),
            Err(lattice_wasm_runtime::WasmRuntimeError::InvalidCapabilityResource)
        );
        let legacy = CapabilityDecl::fs_read(vec!["project:".to_owned()]).expect("legacy");
        assert_eq!(
            manifest(vec![legacy]).map(|_| ()),
            Err(PackageError::InvalidCapability)
        );
        assert_eq!(
            validate_capability_rules_for_api(1, 2, std::slice::from_ref(&fs)),
            Err(PackageError::InvalidCapability)
        );
        assert_eq!(validate_capability_rules_for_api(1, 3, &[fs]), Ok(()));
    }

    #[test]
    fn v1_4_timer_capability_and_tick_interval_roundtrip() {
        use crate::{InstanceMode, Package, Runner};
        use lattice_wasm_runtime::{AccessMode, CapabilityResource, ResourceLevel, TimerPolicy};
        let fs = CapabilityDecl::fs(vec![
            CapabilityResource::try_new("fs", ResourceLevel::Project, "src", AccessMode::Read)
                .expect("fs"),
        ])
        .expect("fs decl");
        let policy = TimerPolicy::try_new(500, 4).expect("policy");
        let timer = CapabilityDecl::timer(policy).expect("timer decl");
        assert!(timer.is_timer());
        assert_eq!(timer.timer_policy(), Some(policy));
        let manifest = Manifest::try_new_v1_4(
            "dev.lattice.stats".to_owned(),
            "0.1.0",
            "lattice:app@1.4.0",
            InstanceMode::Worker,
            Runner::Wasm,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            vec![fs, timer],
            Some(1000),
        )
        .expect("valid 1.4 manifest");
        assert!(manifest.uses_v1_4_layout());
        assert_eq!(manifest.tick_interval_ms(), Some(1000));
        assert_eq!(manifest.timer_policy(), Some(policy));
        let package =
            Package::try_new(manifest, Some(b"r".to_vec()), b"v".to_vec()).expect("package");
        let bytes = package.encode();
        let decoded = Package::decode_verified(&bytes, &package.id()).expect("verifies");
        assert_eq!(decoded, package);
    }

    #[test]
    fn perm_17_statvfs_grant_requires_v1_4_fs_and_accepts_root_prefix() {
        use crate::{InstanceMode, Runner};
        let statvfs = CapabilityDecl::fs(vec![resource(
            "fs",
            ResourceLevel::Global,
            "/",
            AccessMode::Statvfs,
        )])
        .expect("statvfs on root prefix is a valid 1.4 fs resource");
        assert_eq!(
            validate_capability_rules_for_api(1, 3, std::slice::from_ref(&statvfs)),
            Err(PackageError::InvalidResource)
        );
        assert_eq!(
            validate_capability_rules_for_api(1, 4, std::slice::from_ref(&statvfs)),
            Ok(())
        );
        assert_eq!(
            CapabilityResource::try_new(
                "net",
                ResourceLevel::Global,
                "127.0.0.1:443".to_owned(),
                AccessMode::Statvfs
            ),
            Err(lattice_wasm_runtime::WasmRuntimeError::InvalidCapabilityResource)
        );
        let manifest = Manifest::try_new_v1_4(
            "dev.lattice.stats".to_owned(),
            "0.1.0",
            "lattice:app@1.4.0",
            InstanceMode::Worker,
            Runner::Wasm,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            vec![statvfs.clone()],
            None,
        )
        .expect("1.4 manifest accepts statvfs root grant");
        assert_eq!(manifest.capabilities()[0].resources()[0].target(), "/");
        assert_eq!(
            Manifest::try_new_with_declarations(
                "dev.lattice.stats".to_owned(),
                "0.1.0",
                "lattice:app@1.3.0",
                InstanceMode::Worker,
                Runner::Wasm,
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                vec![statvfs],
            ),
            Err(PackageError::InvalidResource)
        );
    }

    #[test]
    fn v1_4_timer_and_tick_validation_rejects_invalid_manifests() {
        use crate::{InstanceMode, Runner};
        use lattice_wasm_runtime::{AccessMode, CapabilityResource, ResourceLevel, TimerPolicy};
        let fs = CapabilityDecl::fs(vec![
            CapabilityResource::try_new("fs", ResourceLevel::Project, "src", AccessMode::Read)
                .expect("fs"),
        ])
        .expect("fs decl");
        let timer = CapabilityDecl::timer(TimerPolicy::try_new(500, 4).expect("policy"))
            .expect("timer decl");
        let id = "dev.lattice.stats";
        assert_eq!(
            Manifest::try_new_with_declarations(
                id.to_owned(),
                "0.1.0",
                "lattice:app@1.3.0",
                InstanceMode::Worker,
                Runner::Wasm,
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                vec![timer.clone()],
            ),
            Err(PackageError::InvalidCapability)
        );
        assert_eq!(
            Manifest::try_new_v1_4(
                id.to_owned(),
                "0.1.0",
                "lattice:app@1.3.0",
                InstanceMode::Worker,
                Runner::Wasm,
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                vec![fs],
                Some(1000),
            ),
            Err(PackageError::InvalidManifest)
        );
        for bad_tick in [50, 400] {
            assert_eq!(
                Manifest::try_new_v1_4(
                    id.to_owned(),
                    "0.1.0",
                    "lattice:app@1.4.0",
                    InstanceMode::Worker,
                    Runner::Wasm,
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    vec![timer.clone()],
                    Some(bad_tick),
                ),
                Err(PackageError::InvalidCapability)
            );
        }
    }
}
