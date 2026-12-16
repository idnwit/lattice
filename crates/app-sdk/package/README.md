# lattice-app-package

Pure contract crate for Lattice app packages: the v1 manifest record, the
canonical package bytes, package identifiers, fail-closed validation, and
version selection. Implements `docs/specs/app_sdk/12-package-manifest.md`,
the identity, canonical-byte, cache-bound, and selection rules of
`docs/specs/app_sdk/12-package-provisioning.md`, and the byte bounds and
canonical `pkg` payloads of `docs/specs/app_sdk/12-package-rpc.md`. The
crate owns no cache, no transfer, no TOML parsing, no I/O, clocks, or
randomness.

## Shape

- [`Manifest`] is a validated v1 manifest. Version 1.0.0 keeps the frozen six-field canonical layout; 1.1.0 appends sorted canonical [`SpawnTemplate`], [`SettingDecl`], and `queries` lists per MF-24 through MF-31 and MF-8; 1.2.0 appends [`CapabilityDecl`] entries with sorted unique `project:<prefix>` resources per MF-32 through MF-38, and 1.3.0 keeps the same layout with structured `{level, target, access}` `CapabilityResource` records per MF-39 through MF-58 while 1.0.0-1.2.0 bytes stay frozen. [`ResourcePrefix`] implements segment-bounded prefix matching. [`Manifest::try_new`] runs the
  manifest checks of the MF validation table in table order: `id` grammar
  and bound, canonical semantic `version`, `api` form and WR-4 range
  (no pre-release per MF-20, and semantic-version precedence `>=1.0.0`
  and `<2.0.0`), scoped mode with a runner (IM-4), known, sorted, and
  unique extension points ([`EXTENSION_POINTS`]), no extensions without
  a runner (EX-26), and the 1.1.0 spawn, settings, and query checks. Invalid
  capability sections in a 1.0.0 manifest fail closed as
  [`PackageError::CapabilitySection`]. [`InstanceMode`] and [`Runner`] encode with the exact
  variant indices of MF-9 and MF-10.
- [`Package`] holds one manifest, an optional runner module, and one
  viewer module. [`Package::try_new`] adds MF-6 and the
  [`MAX_PACKAGE_BYTES`] bound. `Package::encode` and `Package::decode`
  select the 1.0.0, 1.1.0, or 1.2.0 canonical manifest layout from `api`.
- [`Package::encode`] emits the canonical postcard record
  `{ manifest, runner, viewer }` of PP-32. [`Package::decode`] bounds the
  input, decodes, re-encodes, and requires byte equality (PP-37) before
  validating. [`Package::decode_verified`] checks the blake3 hash against
  the requested [`PackageId`] first (PP-14).
- [`PackageId`] is the blake3 hash of canonical bytes, written as
  [`PACKAGE_ID_LEN`] lowercase hex characters (PP-33).
- [`select`] picks at most one package per application id: the higher
  version by semantic-version precedence wins, and equal versions fall to
  the lexicographically greater package identifier (PP-17, PP-19).
- [`SettingsSnapshot`] and [`SettingEntry`] are the canonical postcard
  `SettingsSnapshot` records of ST-37; [`SettingsSnapshot::from_defaults`]
  resolves declared settings to their validated schema defaults for R9
  (ST-35, ST-36), enforces the byte bound, and [`SettingsSnapshot::decode`]
  rejects malformed, non-canonical, unsorted, duplicate, or invalid-name
  entries.
- The `pkg` wire payloads: [`InventoryRequest`], [`InventoryResponse`],
  [`GetRequest`], [`GetResponse`], and [`PkgError`] with the exact
  variant indices of PKR-6 and PKR-9, under [`METHOD_INVENTORY`] and
  [`METHOD_GET`]. [`decode_canonical`] re-encodes and requires byte
  equality (PKR-1); its [`PkgCodecError`] is the reset outcome of PKR-8.
  `validate` on a request parses every identifier (PKR-4) and bounds the
  inventory (PKR-5), answering [`PkgError::InvalidRequest`].
  [`InventoryRequest::precheck`] reads only the list length prefix, so an
  over-bound inventory is refused before its entries are decoded (PKR-19).

The TOML manifest is author-side input; the build step converts it into
a [`Manifest`] and owns the field-set, capability-section, and IM-2
default checks that only TOML text can fail (MF-1, MF-13, MF-15). The
cross-package mode check (PP-6) belongs to the worker cache.

## Usage

```rust
use lattice_app_package::{InstanceMode, Manifest, Package, PackageId, Runner, select};

let manifest = Manifest::try_new(
    "dev.lattice.example".to_owned(),
    "0.1.0",
    "lattice:app@1.0.0",
    InstanceMode::Worker,
    Runner::Wasm,
    vec!["workerpanel".to_owned()],
)?;
let package = Package::try_new(manifest, Some(b"runner".to_vec()), b"viewer".to_vec())?;

let bytes = package.encode();
let id = PackageId::of_bytes(&bytes);
let received = Package::decode_verified(&bytes, &id)?;
assert_eq!(received, package);

let selected = select([(id, received.manifest())]);
assert_eq!(selected.get("dev.lattice.example"), Some(&id));
# Ok::<(), lattice_app_package::PackageError>(())
```

## Bounds

| Constant | Value | Rule |
|---|---|---|
| [`MAX_PACKAGE_BYTES`] | 1,047,552 | PKR-13, PKR-15 |
| [`PKG_MAX_INVENTORY`] | 256 | PKR-5, PKR-14 |
| [`PKG_MAX_CACHED_PACKAGES`] | 1,024 | PP-40, PP-41 |
| [`PKG_MAX_CACHE_BYTES`] | 256 MiB | PP-39, PP-41 |
| [`PKG_FETCH_DEADLINE`] | 30 s | PKR-17, PKR-20 |

PP-39, PP-40, PKR-13, and PKR-14 are compile-time assertions in the
crate tests; the last two check against the RPC `MAX_FRAME_LEN`, so the
contract carries no production edge to the RPC crate.

## Errors

Every failure is a [`PackageError`] with a stable
[`code`](PackageError::code). Errors never carry package bytes.
