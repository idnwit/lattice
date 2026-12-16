# lattice-app-package-build

Author-side package build step of PP-35 in
`docs/specs/app_sdk/12-package-provisioning.md`: it converts an authored
TOML manifest into the validated `Manifest` record of
`docs/specs/app_sdk/12-package-manifest.md`, then packs it with the runner
and viewer modules into a `lattice_app_package::Package`. The crate does
no I/O; callers read the manifest text and module bytes. Canonical bytes,
package ids, and every record-level check stay in `lattice-app-package`.

## Usage

```rust
use lattice_app_package::Package;
use lattice_app_package_build::{BuildError, build_package};

let manifest = r#"
id = "dev.lattice.example"
version = "0.1.0"
api = "lattice:app@1.0.0"
instance_mode = "worker"
runner = "wasm"

[[extensions]]
point = "workerpanel"
"#;
let package = build_package(manifest, Some(b"runner".to_vec()), b"viewer".to_vec())?;
let bytes = package.encode();
assert_eq!(Package::decode_verified(&bytes, &package.id()).ok(), Some(package));

let refused = build_package("runner = \"wasm\"\n[permissions]\n", None, Vec::new());
assert_eq!(refused, Err(BuildError::CapabilitySection));
# Ok::<(), BuildError>(())
```

## Design

`manifest_from_toml` runs its checks in the order of the MF validation
table and stops at the first failure (MF-19):

1. Syntax: the text parses as TOML ([`BuildError::Syntax`]).
2. Field set: every top-level key is a field of the MF field table or a
   section of the invalid-section table, and every `[[extensions]]` entry
   holds only `point` ([`BuildError::UnknownField`], MF-1, MF-11). The
   invalid sections are left to the next, more specific check.
3. Capability sections: for `api` `1.1.0`+ within major 1, `[[spawn]]`,
   `[settings.<name>]`, and `queries` are converted; for `api` `1.2.0`+,
   `[[capabilities]]` entries with `name` and `resources` are converted;
   1.3.0 resources are structured `{level, target, access}` tables per
   MF-39 through MF-50; `ports` and `permissions` stay refused in every
   1.x version, and every
   capability section is refused for `1.0.0` ([`BuildError::CapabilitySection`],
   MF-15, MF-26, MF-31, MF-37).
4. Field types: `id`, `version`, `api`, and `runner` are required strings;
   `instance_mode` is `pane`, `project`, or `worker`; `runner` is `wasm`
   or `none` ([`BuildError::InvalidField`], MF-12).
5. Defaults and order: an omitted `instance_mode` is written as `pane`
   (MF-13), an omitted `extensions` as empty, extension points, spawn
   templates and their env entries, settings, and queries are sorted
   byte-wise (MF-14, MF-28, MF-30), and capability resources are
   canonicalized, sorted byte-wise, and deduplicated (MF-35).
6. Contract checks: `Manifest::try_new` and `Package::try_new`, reported as
   [`BuildError::Package`], including the pre-release `api` refusal of
   MF-20 and the runner-module check of MF-6.

An omitted `runner` is refused, because MF-12 requires every field and
only `instance_mode` has a default (MF-13).
TBD: does the spec settle the omitted-`runner` question of
`12-package-manifest.md` differently?

## Errors

Every failure is a [`BuildError`] with a stable
[`code`](BuildError::code). Errors never carry manifest text or module
bytes.
