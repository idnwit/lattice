# Package manifest

Status: draft
Owns: the v1 package manifest field set, its canonical record encoding, and its fail-closed validation.

Abstract: every package carries exactly one manifest per [12-package-provisioning.md](12-package-provisioning.md). This child fixes the v1 fields, their canonical record, and the checks that make a package invalid. Field semantics stay in their owning specs; this file only names them and links. Any capability section is invalid in v1 because no capability import exists per WR-20 of [15-wasm-runtime.md](15-wasm-runtime.md).

```toml
id = "dev.lattice.example"
version = "0.1.0"
api = "lattice:app@1.0.0"
instance_mode = "worker"
runner = "wasm"

[[extensions]]
point = "workerpanel"
```

## Fields

Authors write TOML; the canonical record of the canonical-record section is what packages carry, per PP-34 through PP-36 of [12-package-provisioning.md](12-package-provisioning.md).

| Field | Canonical type | Meaning | Owning rule |
|---|---|---|---|
| `id` | string | Application id | MF-3, PP-4 of [12-package-provisioning.md](12-package-provisioning.md) |
| `version` | string | Application version, a semantic version | MF-4, PP-19 of [12-package-provisioning.md](12-package-provisioning.md) |
| `api` | string | WIT package id and version | MF-5, PP-25 of [12-package-provisioning.md](12-package-provisioning.md), WR-4 of [15-wasm-runtime.md](15-wasm-runtime.md) |
| `instance_mode` | enum `InstanceMode` | Instance mode | IM-1 and IM-2 of [00-instance-modes.md](00-instance-modes.md) |
| `runner` | enum `Runner` | Runner presence | MF-6, PR-24 and PR-25 of [03-process.md](03-process.md) |
| `extensions` | list of `Extension` | Extension point contributions, TOML `[[extensions]]` | EX-17 through EX-26 of [09-extensions.md](09-extensions.md) |

- MF-1: A v1 manifest holds only the fields of the table above.
- MF-2: Each field keeps the meaning of its owning rule, and this file never redefines it.
- MF-3: `id` is one or more nonempty PM-1 segments joined by `.`, as PM-7 of [13-platform-methods.md](13-platform-methods.md) requires.
- MF-4: `version` is a semantic version string.
- MF-5: `api` names the WIT package id and version as `lattice:app@<semantic version>`.
- MF-6: The package `runner` module is present exactly when `runner` is `wasm`, and absent exactly when it is `none`.
- MF-7: `id` fits `IDIR_MAX_APP_BYTES` of [11-instance-directory.md](11-instance-directory.md), because the directory record carries it.
- MF-20: A host refuses an `api` whose semantic version carries a pre-release identifier, even inside the WR-4 range of [15-wasm-runtime.md](15-wasm-runtime.md).

## Canonical record

- MF-8: The canonical manifest is the canonical postcard record `Manifest` with the fields of the field table in table order, normative byte-for-byte.
- MF-9: Enum `InstanceMode` encodes exactly `0 = pane`, `1 = project`, `2 = worker`.
- MF-10: Enum `Runner` encodes exactly `0 = wasm`, `1 = none`.
- MF-11: Record `Extension` is exactly `{ point: string }`.
- MF-12: Every field of `Manifest` is required, including `instance_mode` and `runner`.
- MF-13: The build step writes the IM-2 default `pane` explicitly when the TOML omits `instance_mode`.
- MF-14: `extensions` is sorted byte-wise ascending by `point`.
- MF-22: The build step sorts authored extension points byte-wise, so the extension-order check fails only on input the build step did not produce.

## Sections invalid in v1

| Section | Reason |
|---|---|
| `[[spawn]]` per [03-process.md](03-process.md) | Process capability absent per WR-20 |
| `[settings.<name>]` per [07-settings.md](07-settings.md) | Settings capability absent per WR-20 |
| `[ports.<name>]` per [06-ports.md](06-ports.md) | Ports capability absent per WR-20 |
| `[permissions]` | No grant exists to request per WR-19 and WR-21 |

- MF-15: A manifest containing any section of this table is invalid.
- MF-16: Rejecting these sections is the v1 proof of the fail-closed grant path.
- MF-21: The field-set check exempts the sections of this table, so the capability-section check reports them.

## Validation

- MF-17: A worker never installs a package whose manifest fails any check of this table.
- MF-18: A deck never loads a viewer from a package whose manifest fails any check of this table.
- MF-19: Validation is fail-closed: the first failed check invalidates the whole package.
- MF-23: The build step runs the types check after the capability-section check and before every later check of this table.

| Check | Invalid when | Owning rule |
|---|---|---|
| Field set | Any key or section outside the field table and the invalid-section table is present | MF-1, MF-21 |
| Capability sections | Any section of the invalid-section table is present | MF-15 |
| Types | A required field is missing, or a field has the wrong type or spelling | MF-12, MF-23 |
| Canonical form | The record is not canonical | MF-8, PP-37 of [12-package-provisioning.md](12-package-provisioning.md) |
| `id` | Malformed or over its bound | MF-3, MF-7 |
| `version` | Not a semantic version | MF-4 |
| `api` | Malformed, pre-release, or outside the accepted range | MF-5, MF-20, WR-4 |
| Scoped mode | `project` or `worker` with `runner` `none` | IM-4 |
| Runner module | Runner module presence mismatches `runner` | MF-6 |
| Extension point | `point` names an unknown point | EX-19 |
| Extension order | `extensions` is unsorted | MF-14, MF-22 |
| Duplicate extension | Two entries name one point | EX-23 |
| Viewer-only extensions | `runner` `none` with any extension entry | EX-26 |
| Mode change | The application id already exists with another instance mode | PP-6 |

## Open questions

- TBD: when the TOML omits `runner`, does the build step write `wasm` or refuse the manifest?
- TBD: which manifest fields does a later version add for capabilities, and how are they granted?
