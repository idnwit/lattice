use lattice_app_package::{InstanceMode, Package, PackageError, Runner};

use crate::{BuildError, build_package, manifest_from_toml};

/// The worked example of `docs/specs/app_sdk/12-package-manifest.md`.
const SPEC_EXAMPLE: &str = r#"
id = "dev.lattice.example"
version = "0.1.0"
api = "lattice:app@1.0.0"
instance_mode = "worker"
runner = "wasm"

[[extensions]]
point = "workerpanel"
"#;

/// The head of a valid manifest; cases append to it.
const HEAD: &str = r#"
id = "dev.lattice.example"
version = "0.1.0"
api = "lattice:app@1.0.0"
"#;

fn with_head(rest: &str) -> String {
    format!("{HEAD}{rest}")
}

#[test]
fn spec_example_converts_field_by_field() {
    let manifest = manifest_from_toml(SPEC_EXAMPLE).expect("spec example is valid");
    assert_eq!(manifest.id(), "dev.lattice.example");
    assert_eq!(manifest.version().to_string(), "0.1.0");
    assert_eq!(manifest.api(), "lattice:app@1.0.0");
    assert_eq!(manifest.instance_mode(), InstanceMode::Worker);
    assert_eq!(manifest.runner(), Runner::Wasm);
    assert_eq!(manifest.extension_points(), ["workerpanel".to_owned()]);
}

#[test]
fn omitted_instance_mode_is_written_as_pane_mf_13() {
    let manifest = manifest_from_toml(&with_head("runner = \"none\"\n")).expect("valid");
    assert_eq!(manifest.instance_mode(), InstanceMode::Pane);
    assert_eq!(manifest.runner(), Runner::None);
}

#[test]
fn every_instance_mode_and_runner_spelling_converts() {
    let cases = [
        ("pane", "wasm", InstanceMode::Pane, Runner::Wasm),
        ("project", "wasm", InstanceMode::Project, Runner::Wasm),
        ("worker", "wasm", InstanceMode::Worker, Runner::Wasm),
        ("pane", "none", InstanceMode::Pane, Runner::None),
    ];
    for (mode, runner, want_mode, want_runner) in cases {
        let text = with_head(&format!(
            "instance_mode = \"{mode}\"\nrunner = \"{runner}\"\n"
        ));
        let manifest = manifest_from_toml(&text).expect("valid");
        assert_eq!(
            (manifest.instance_mode(), manifest.runner()),
            (want_mode, want_runner),
            "case={mode}/{runner}"
        );
    }
}

#[test]
fn authored_extensions_are_sorted_byte_wise_mf_14() {
    let text = with_head(
        "runner = \"wasm\"\n[[extensions]]\npoint = \"workerpanel\"\n\
         [[extensions]]\npoint = \"statusbar\"\n[[extensions]]\npoint = \"tools\"\n",
    );
    let manifest = manifest_from_toml(&text).expect("valid");
    assert_eq!(
        manifest.extension_points(),
        ["statusbar", "tools", "workerpanel"].map(str::to_owned)
    );
}

fn assert_refused(cases: &[(&str, String, BuildError)]) {
    for (name, text, want) in cases {
        assert_eq!(manifest_from_toml(text), Err(*want), "case={name}");
    }
}

/// Cases appended to [`HEAD`]: name, rest of the manifest, expected error.
fn head_cases(
    cases: &[(&'static str, &str, BuildError)],
) -> Vec<(&'static str, String, BuildError)> {
    cases
        .iter()
        .map(|(name, rest, want)| (*name, with_head(rest), *want))
        .collect()
}

#[test]
fn toml_syntax_and_field_set_violations_are_refused_mf_1() {
    use BuildError::{Syntax, UnknownField};
    assert_refused(&[("syntax", "id = ".to_owned(), Syntax)]);
    assert_refused(&head_cases(&[
        (
            "duplicate key",
            "runner = \"wasm\"\nrunner = \"wasm\"\n",
            Syntax,
        ),
        (
            "unknown key",
            "runner = \"wasm\"\nname = \"x\"\n",
            UnknownField,
        ),
        (
            "unknown table",
            "runner = \"wasm\"\n[package]\nx = 1\n",
            UnknownField,
        ),
        (
            "unknown extension key",
            "runner = \"wasm\"\n[[extensions]]\npoint = \"tools\"\nicon = \"x\"\n",
            UnknownField,
        ),
        (
            "field set before capability",
            "runner = \"wasm\"\nname = \"x\"\n[permissions]\n",
            UnknownField,
        ),
    ]));
}

#[test]
fn capability_sections_are_refused_mf_15() {
    use BuildError::CapabilitySection;
    assert_refused(&head_cases(&[
        (
            "spawn",
            "runner = \"wasm\"\n[[spawn]]\ncmd = \"sh\"\n",
            CapabilitySection,
        ),
        (
            "settings",
            "runner = \"wasm\"\n[settings.theme]\nkind = \"x\"\n",
            CapabilitySection,
        ),
        (
            "ports",
            "runner = \"wasm\"\n[ports.web]\nport = 80\n",
            CapabilitySection,
        ),
        (
            "dotted ports",
            "runner = \"wasm\"\nports.web = 80\n",
            CapabilitySection,
        ),
        (
            "permissions",
            "runner = \"wasm\"\n[permissions]\n",
            CapabilitySection,
        ),
    ]));
}

#[test]
fn missing_or_mistyped_fields_are_refused_mf_12() {
    use BuildError::InvalidField;
    assert_refused(&[
        (
            "missing id",
            fields_text(None, "\"0.1.0\"", "1.0.0"),
            InvalidField,
        ),
        (
            "version type",
            fields_text(Some("a.b"), "1", "1.0.0"),
            InvalidField,
        ),
        ("missing runner", HEAD.to_owned(), InvalidField),
    ]);
    assert_refused(&head_cases(&[
        (
            "unknown mode",
            "instance_mode = \"global\"\nrunner = \"wasm\"\n",
            InvalidField,
        ),
        ("unknown runner", "runner = \"js\"\n", InvalidField),
        (
            "extensions type",
            "runner = \"wasm\"\nextensions = \"tools\"\n",
            InvalidField,
        ),
    ]));
}

/// A manifest with a WASM runner; `version` is raw TOML, `api` the
/// `lattice:app` version text.
fn fields_text(id: Option<&str>, version: &str, api: &str) -> String {
    let id = id.map(|id| format!("id = \"{id}\"\n")).unwrap_or_default();
    format!("{id}version = {version}\napi = \"lattice:app@{api}\"\nrunner = \"wasm\"\n")
}

#[test]
fn contract_checks_refuse_pre_release_api_and_bad_fields_mf_20() {
    use PackageError::{InvalidApi, InvalidAppId, InvalidVersion, UnsupportedApi};
    let cases = [
        (
            "pre-release api",
            "a.b",
            "\"0.1.0\"",
            "1.1.0-rc.1",
            UnsupportedApi,
        ),
        (
            "api out of range",
            "a.b",
            "\"0.1.0\"",
            "2.0.0",
            UnsupportedApi,
        ),
        ("api malformed", "a.b", "\"0.1.0\"", "1", InvalidApi),
        ("app id", "Dev..x", "\"0.1.0\"", "1.0.0", InvalidAppId),
        ("version", "a.b", "\"1.0\"", "1.0.0", InvalidVersion),
    ];
    for (name, id, version, api, want) in cases {
        let text = fields_text(Some(id), version, api);
        assert_eq!(
            manifest_from_toml(&text),
            Err(BuildError::Package(want)),
            "case={name}"
        );
    }
}

#[test]
fn contract_checks_refuse_bad_modes_and_extensions() {
    use BuildError::Package as Contract;
    use PackageError::{
        DuplicateExtension, ExtensionsWithoutRunner, ScopedModeWithoutRunner, UnknownExtensionPoint,
    };
    assert_refused(&head_cases(&[
        (
            "scoped without runner",
            "instance_mode = \"worker\"\nrunner = \"none\"\n",
            Contract(ScopedModeWithoutRunner),
        ),
        (
            "unknown point",
            "runner = \"wasm\"\n[[extensions]]\npoint = \"sidebar\"\n",
            Contract(UnknownExtensionPoint),
        ),
        (
            "duplicate point",
            "runner = \"wasm\"\n[[extensions]]\npoint = \"tray\"\n[[extensions]]\npoint = \"tray\"\n",
            Contract(DuplicateExtension),
        ),
        (
            "viewer-only extension",
            "runner = \"none\"\n[[extensions]]\npoint = \"tray\"\n",
            Contract(ExtensionsWithoutRunner),
        ),
    ]));
}

#[test]
fn capability_section_fails_before_contract_checks_mf_19() {
    let text = "id = \"Bad\"\nversion = \"x\"\napi = \"lattice:app@1.0.0-rc.1\"\nrunner = \"wasm\"\n[[spawn]]\n";
    assert_eq!(manifest_from_toml(text), Err(BuildError::CapabilitySection));
}

#[test]
fn built_package_round_trips_through_decode_verified() {
    let package = build_package(SPEC_EXAMPLE, Some(b"runner".to_vec()), b"viewer".to_vec())
        .expect("valid package");
    let bytes = package.encode();
    let decoded = Package::decode_verified(&bytes, &package.id()).expect("verifies");
    assert_eq!(decoded, package);
    assert_eq!(decoded.runner(), Some(b"runner".as_slice()));
    assert_eq!(decoded.viewer(), b"viewer");
}

#[test]
fn runner_module_presence_must_match_the_manifest_mf_6() {
    let viewer_only = with_head("runner = \"none\"\n");
    let cases = [
        ("wasm without module", SPEC_EXAMPLE.to_owned(), None),
        ("none with module", viewer_only, Some(b"runner".to_vec())),
    ];
    for (name, text, runner) in cases {
        assert_eq!(
            build_package(&text, runner, b"viewer".to_vec()),
            Err(BuildError::Package(PackageError::RunnerMismatch)),
            "case={name}"
        );
    }
}

#[test]
fn package_errors_keep_their_contract_code() {
    let error = BuildError::Package(PackageError::UnsupportedApi);
    assert_eq!(error.code(), PackageError::UnsupportedApi.code());
    assert_eq!(
        BuildError::CapabilitySection.code(),
        "package_build.capability_section"
    );
}

const V1_1_EXAMPLE: &str = r#"
id = "dev.lattice.example"
version = "0.1.0"
api = "lattice:app@1.1.0"
instance_mode = "pane"
runner = "wasm"
queries = ["zeta", "alpha"]

[[spawn]]
name = "zeta"
argv = ["sh", "-l"]
env = ["B=2", "A=1"]

[[spawn]]
name = "alpha"
argv = ["$SHELL"]

[settings.theme]
type = "enum"
values = ["light", "dark"]
default = "dark"
scope = "device"
title = "Theme"
description = "Color theme"

[settings.font_size]
type = "int"
min = 8
max = 32
default = 13
scope = "user"
title = "Font size"
description = "Terminal font size"
"#;

#[test]
fn v1_1_manifest_converts_sorts_and_roundtrips_capabilities() {
    use lattice_app_package::{SettingScope, SettingType, SettingValue};
    let manifest = manifest_from_toml(V1_1_EXAMPLE).expect("1.1 manifest is valid");
    assert_eq!(manifest.api(), "lattice:app@1.1.0");
    let names: Vec<&str> = manifest.spawn().iter().map(|t| t.name()).collect();
    assert_eq!(names, ["alpha", "zeta"]);
    assert_eq!(manifest.spawn()[1].env(), ["A=1", "B=2"]);
    let settings: Vec<&str> = manifest.settings().iter().map(|s| s.name()).collect();
    assert_eq!(settings, ["font_size", "theme"]);
    assert_eq!(manifest.settings()[0].setting_type(), SettingType::Int);
    assert_eq!(
        manifest.settings()[0].default_value(),
        &SettingValue::Int(13)
    );
    assert_eq!(manifest.settings()[0].setting_scope(), SettingScope::User);
    assert_eq!(manifest.settings()[1].setting_type(), SettingType::Enum);
    assert_eq!(
        manifest.settings()[1].default_value(),
        &SettingValue::Text("dark".to_owned())
    );
    assert_eq!(manifest.queries(), ["alpha", "zeta"]);
    let package = build_package(V1_1_EXAMPLE, Some(b"runner".to_vec()), b"viewer".to_vec())
        .expect("1.1 package builds");
    let bytes = package.encode();
    let decoded = Package::decode_verified(&bytes, &package.id()).expect("verifies");
    assert_eq!(decoded, package);
}

#[test]
fn v1_1_optional_setting_may_omit_default_as_unset() {
    use lattice_app_package::SettingValue;
    let text = r#"
id = "dev.lattice.example"
version = "0.1.0"
api = "lattice:app@1.1.0"
runner = "none"
[settings.extra]
type = "string"
optional = true
scope = "user"
title = "Extra"
description = "Optional extra"
"#;
    let manifest = manifest_from_toml(text).expect("optional unset is valid");
    assert_eq!(manifest.settings()[0].default_value(), &SettingValue::Unset);
    assert!(manifest.settings()[0].optional());
}

#[test]
fn v1_1_capability_sections_reject_ports_permissions_and_bad_shapes() {
    use BuildError::{CapabilitySection, InvalidField, UnknownField};
    let with = |extra: &str| format!("{V1_1_EXAMPLE}\n{extra}\n");
    let cases = [
        ("ports", "[ports.web]\nport = 80\n", CapabilitySection),
        ("permissions", "[permissions]\n", CapabilitySection),
        (
            "spawn-extra-key",
            "[[spawn]]\nname = \"x\"\nargv = [\"sh\"]\ncmd = \"sh\"\n",
            UnknownField,
        ),
        (
            "setting-extra-key",
            "[settings.choice]\ntype = \"bool\"\ndefault = true\nscope = \"user\"\ntitle = \"C\"\ndescription = \"d\"\nkind = \"x\"\n",
            UnknownField,
        ),
    ];
    for (name, extra, want) in cases {
        let text = with(extra);
        assert_eq!(manifest_from_toml(&text), Err(want), "case={name}");
    }
    let queries_type =
        V1_1_EXAMPLE.replace("queries = [\"zeta\", \"alpha\"]", "queries = \"alpha\"");
    assert_eq!(
        manifest_from_toml(&queries_type),
        Err(InvalidField),
        "case=queries-type"
    );
    let text = V1_1_EXAMPLE.replace(
        "type = \"int\"\nmin = 8\nmax = 32\ndefault = 13",
        "type = \"int\"\nmin = 8\nmax = 32\ndefault = \"big\"",
    );
    assert_eq!(manifest_from_toml(&text), Err(InvalidField));
    let text = V1_1_EXAMPLE.replace("type = \"enum\"", "type = \"choice\"");
    assert_eq!(manifest_from_toml(&text), Err(InvalidField));
    let text = V1_1_EXAMPLE.replace("scope = \"device\"", "scope = \"global\"");
    assert_eq!(manifest_from_toml(&text), Err(InvalidField));
}

#[test]
fn v1_1_capability_contract_errors_flow_through_build_error() {
    use lattice_app_package::PackageError;
    let dup = format!("{V1_1_EXAMPLE}\n[[spawn]]\nname = \"alpha\"\nargv = [\"sh\"]\n");
    assert_eq!(
        manifest_from_toml(&dup),
        Err(BuildError::Package(PackageError::DuplicateSpawnTemplate))
    );
    let worker = V1_1_EXAMPLE.replace("scope = \"user\"", "scope = \"worker\"");
    assert_eq!(
        manifest_from_toml(&worker),
        Err(BuildError::Package(PackageError::SettingScopeNotAllowed))
    );
    let bad_query = V1_1_EXAMPLE.replace(
        "queries = [\"zeta\", \"alpha\"]",
        "queries = [\"Bad.Name\"]",
    );
    assert_eq!(
        manifest_from_toml(&bad_query),
        Err(BuildError::Package(PackageError::InvalidQuery))
    );
    let one_0 = "id = \"dev.lattice.example\"\nversion = \"0.1.0\"\napi = \"lattice:app@1.0.0\"\nrunner = \"wasm\"\nqueries = [\"echo\"]\n";
    assert_eq!(
        manifest_from_toml(one_0),
        Err(BuildError::CapabilitySection)
    );
}

const V1_2_EXAMPLE: &str = r#"
id = "dev.lattice.example"
version = "0.1.0"
api = "lattice:app@1.2.0"
instance_mode = "project"
runner = "wasm"

[[capabilities]]
name = "fs-read"
resources = ["project:/src", "project:src", "project:/"]
"#;

#[test]
fn v1_2_capabilities_parse_and_canonicalize_resources() {
    let manifest = manifest_from_toml(V1_2_EXAMPLE).expect("1.2 manifest is valid");
    assert_eq!(manifest.api(), "lattice:app@1.2.0");
    assert!(manifest.uses_v1_2_layout());
    assert_eq!(manifest.capabilities().len(), 1);
    let capability = &manifest.capabilities()[0];
    assert_eq!(capability.name(), "fs-read");
    assert_eq!(
        capability
            .resources()
            .iter()
            .map(|resource| format!("project:{}", resource.target()))
            .collect::<Vec<_>>(),
        ["project:", "project:src"]
    );
    let package = build_package(V1_2_EXAMPLE, Some(b"runner".to_vec()), b"viewer".to_vec())
        .expect("1.2 package builds");
    let bytes = package.encode();
    let decoded = Package::decode_verified(&bytes, &package.id()).expect("verifies");
    assert_eq!(decoded, package);
}

#[test]
fn v1_2_capability_section_and_field_errors_are_refused() {
    use BuildError::CapabilitySection;
    let one_1 = V1_2_EXAMPLE.replace("lattice:app@1.2.0", "lattice:app@1.1.0");
    assert_eq!(manifest_from_toml(&one_1), Err(CapabilitySection));
    let one_0 = V1_2_EXAMPLE.replace("lattice:app@1.2.0", "lattice:app@1.0.0");
    assert_eq!(manifest_from_toml(&one_0), Err(CapabilitySection));
    let extra = format!(
        "{V1_2_EXAMPLE}\n[[capabilities]]\nname = \"fs-read\"\nresources = [\"project:\"]\nextra = 1\n"
    );
    assert_eq!(manifest_from_toml(&extra), Err(BuildError::UnknownField));
    let bad_type = V1_2_EXAMPLE.replace(
        "resources = [\"project:/src\", \"project:src\", \"project:/\"]",
        "resources = \"project:\"",
    );
    assert_eq!(manifest_from_toml(&bad_type), Err(BuildError::InvalidField));
    let unknown = V1_2_EXAMPLE.replace("name = \"fs-read\"", "name = \"fs-write\"");
    assert_eq!(
        manifest_from_toml(&unknown),
        Err(BuildError::Package(
            lattice_app_package::PackageError::InvalidCapability
        ))
    );
    let bad_resource = V1_2_EXAMPLE.replace("\"project:/src\"", "\"project:../src\"");
    assert_eq!(
        manifest_from_toml(&bad_resource),
        Err(BuildError::Package(
            lattice_app_package::PackageError::InvalidResource
        ))
    );
    let empty = V1_2_EXAMPLE.replace(
        "resources = [\"project:/src\", \"project:src\", \"project:/\"]",
        "resources = []",
    );
    assert_eq!(
        manifest_from_toml(&empty),
        Err(BuildError::Package(
            lattice_app_package::PackageError::InvalidCapability
        ))
    );
    let dup = format!(
        "{V1_2_EXAMPLE}\n[[capabilities]]\nname = \"fs-read\"\nresources = [\"project:\"]\n"
    );
    assert_eq!(
        manifest_from_toml(&dup),
        Err(BuildError::Package(
            lattice_app_package::PackageError::DuplicateCapability
        ))
    );
}

const V1_3_EXAMPLE: &str = r#"
id = "dev.lattice.example"
version = "0.1.0"
api = "lattice:app@1.3.0"
instance_mode = "project"
runner = "wasm"

[[capabilities]]
name = "fs"
resources = [
  { level = "project", target = "/src/", access = "read-write" },
  { level = "global", target = "/var/data", access = "read" },
  { level = "project", target = "src", access = "read-write" },
]

[[capabilities]]
name = "net"
resources = [
  { level = "global", target = "127.0.0.1:443", access = "read-write" },
]
"#;

#[test]
fn v1_3_capabilities_parse_canonicalize_and_roundtrip() {
    let manifest = manifest_from_toml(V1_3_EXAMPLE).expect("1.3 manifest is valid");
    assert!(manifest.uses_v1_3_layout());
    assert_eq!(manifest.capabilities().len(), 2);
    assert_eq!(manifest.capabilities()[0].name(), "fs");
    assert_eq!(manifest.capabilities()[0].resources().len(), 2);
    assert_eq!(manifest.capabilities()[0].resources()[0].target(), "src");
    assert_eq!(
        manifest.capabilities()[0].resources()[1].target(),
        "/var/data"
    );
    assert_eq!(manifest.capabilities()[1].name(), "net");
    assert_eq!(
        manifest.capabilities()[1].resources()[0].target(),
        "127.0.0.1:443"
    );
    let package = build_package(V1_3_EXAMPLE, Some(b"runner".to_vec()), b"viewer".to_vec())
        .expect("1.3 package builds");
    let bytes = package.encode();
    let decoded = Package::decode_verified(&bytes, &package.id()).expect("verifies");
    assert_eq!(decoded, package);
}

#[test]
fn v1_3_capability_errors_fail_closed() {
    use lattice_app_package::PackageError;
    let string_resource = V1_3_EXAMPLE.replace(
        "{ level = \"global\", target = \"/var/data\", access = \"read\" }",
        "\"project:src\"",
    );
    assert_eq!(
        manifest_from_toml(&string_resource),
        Err(BuildError::InvalidField)
    );
    let bad_level = V1_3_EXAMPLE.replace("level = \"global\"", "level = \"user\"");
    assert_eq!(
        manifest_from_toml(&bad_level),
        Err(BuildError::InvalidField)
    );
    let bad_access = V1_3_EXAMPLE.replace("access = \"read-write\"", "access = \"all\"");
    assert_eq!(
        manifest_from_toml(&bad_access),
        Err(BuildError::InvalidField)
    );
    let bad_global = V1_3_EXAMPLE.replace("target = \"/var/data\"", "target = \"/\"");
    assert_eq!(
        manifest_from_toml(&bad_global),
        Err(BuildError::Package(PackageError::InvalidResource))
    );
    let legacy_name = V1_3_EXAMPLE.replace("name = \"fs\"", "name = \"fs-read\"");
    assert_eq!(
        manifest_from_toml(&legacy_name),
        Err(BuildError::Package(PackageError::InvalidCapability))
    );
    let unknown_field = V1_3_EXAMPLE.replace("access = \"read\"", "access = \"read\", extra = 1");
    assert_eq!(
        manifest_from_toml(&unknown_field),
        Err(BuildError::UnknownField)
    );
}

const V1_4_EXAMPLE: &str = r#"
id = "dev.lattice.stats"
version = "0.1.0"
api = "lattice:app@1.4.0"
instance_mode = "worker"

[runner]
tick_interval_ms = 5000

[[capabilities]]
name = "timer"
min_interval_ms = 1000
max_active = 4
"#;

#[test]
fn v1_4_fs_root_statvfs_grant_parses_and_v1_3_rejects_it() {
    let v1_4 = r#"
id = "dev.lattice.stats"
version = "0.1.0"
api = "lattice:app@1.4.0"
instance_mode = "worker"
runner = "wasm"

[[capabilities]]
name = "fs"
resources = [{ level = "global", target = "/", access = "statvfs" }]
"#;
    let manifest = manifest_from_toml(v1_4).expect("1.4 root statvfs grant is valid");
    let resource = &manifest.capabilities()[0].resources()[0];
    assert_eq!(resource.target(), "/");
    assert_eq!(resource.access().as_str(), "statvfs");
    let v1_3 = v1_4.replace("lattice:app@1.4.0", "lattice:app@1.3.0");
    assert_eq!(
        manifest_from_toml(&v1_3),
        Err(BuildError::Package(
            lattice_app_package::PackageError::InvalidResource
        ))
    );
}

#[test]
fn v1_4_timer_and_tick_parse_defaults_and_roundtrip() {
    let manifest = manifest_from_toml(V1_4_EXAMPLE).expect("1.4 manifest is valid");
    assert!(manifest.uses_v1_4_layout());
    assert_eq!(manifest.tick_interval_ms(), Some(5000));
    let policy = manifest.timer_policy().expect("timer policy");
    assert_eq!(policy.min_interval_ms(), 1000);
    assert_eq!(policy.max_active(), 4);

    let package = build_package(V1_4_EXAMPLE, Some(b"runner".to_vec()), b"viewer".to_vec())
        .expect("1.4 package builds");
    let bytes = package.encode();
    let decoded = Package::decode_verified(&bytes, &package.id()).expect("verifies");
    assert_eq!(decoded, package);

    let defaults = r#"
id = "dev.lattice.stats"
version = "0.1.0"
api = "lattice:app@1.4.0"
instance_mode = "worker"
runner = "wasm"

[[capabilities]]
name = "timer"
"#;
    let parsed = manifest_from_toml(defaults).expect("defaults valid");
    assert_eq!(parsed.tick_interval_ms(), None);
    let default_policy = parsed.timer_policy().expect("default policy");
    assert_eq!(default_policy.min_interval_ms(), 100);
    assert_eq!(default_policy.max_active(), 16);
}

#[test]
fn v1_4_timer_and_tick_errors_fail_closed() {
    use lattice_app_package::PackageError;

    let with_resources = format!("{V1_4_EXAMPLE}\nresources = []\n");
    assert_eq!(
        manifest_from_toml(&with_resources),
        Err(BuildError::UnknownField)
    );
    let unknown_timer_key = V1_4_EXAMPLE.replace("max_active = 4", "max_active = 4\nextra = true");
    assert_eq!(
        manifest_from_toml(&unknown_timer_key),
        Err(BuildError::UnknownField)
    );
    let tick_on_v1_3 =
        V1_4_EXAMPLE.replace("api = \"lattice:app@1.4.0\"", "api = \"lattice:app@1.3.0\"");
    assert_eq!(
        manifest_from_toml(&tick_on_v1_3),
        Err(BuildError::InvalidField)
    );
    let timer_on_v1_3 = r#"
id = "dev.lattice.stats"
version = "0.1.0"
api = "lattice:app@1.3.0"
instance_mode = "worker"
runner = "wasm"

[[capabilities]]
name = "timer"
"#;
    assert_eq!(
        manifest_from_toml(timer_on_v1_3),
        Err(BuildError::InvalidField)
    );
    let tick_below_min = V1_4_EXAMPLE.replace("tick_interval_ms = 5000", "tick_interval_ms = 500");
    assert_eq!(
        manifest_from_toml(&tick_below_min),
        Err(BuildError::Package(PackageError::InvalidCapability))
    );
    let min_below_floor = V1_4_EXAMPLE.replace("min_interval_ms = 1000", "min_interval_ms = 50");
    assert_eq!(
        manifest_from_toml(&min_below_floor),
        Err(BuildError::InvalidField)
    );
    let max_active_zero = V1_4_EXAMPLE.replace("max_active = 4", "max_active = 0");
    assert_eq!(
        manifest_from_toml(&max_active_zero),
        Err(BuildError::InvalidField)
    );
}
