# Package manifest
Status: draft
Owns: the v1 package manifest fields, versioned canonical record encodings, and fail-closed validation.
Abstract: every package carries exactly one manifest per [12-package-provisioning.md](12-package-provisioning.md). This child fixes the fields, versioned canonical records, and checks that make a package invalid. Field semantics stay in their owning specs; this file names them and links. Version 1.0.0 keeps the frozen manifest bytes and rejects every capability section; version 1.1.0 and later 1.x add built-in trusted `[[spawn]]`, `[settings]`, and `queries` declarations, and 1.2.0 adds hard-coded `[[capabilities]]` declarations, while 1.3.0 adds structured capability resources per [12-package-manifest-1-3.md](12-package-manifest-1-3.md).

```mermaid
flowchart LR
    toml["app.toml"] --> build["build step: convert, sort, validate"]
    build --> manifest["Manifest canonical record"]
    manifest --> package["Package bytes { manifest, runner, viewer }"]
```

## Fields
| Field | Canonical type | Meaning | Owning rule |
|---|---|---|---|
| `id` | string | Application id | MF-3, PP-4 of [12-package-provisioning.md](12-package-provisioning.md) |
| `version` | string | Application version, a semantic version | MF-4, PP-19 of [12-package-provisioning.md](12-package-provisioning.md) |
| `api` | string | WIT package id and version | MF-5, PP-25 of [12-package-provisioning.md](12-package-provisioning.md), WR-4 of [15-wasm-runtime.md](15-wasm-runtime.md) |
| `instance_mode` | enum `InstanceMode` | Instance mode | IM-1 and IM-2 of [00-instance-modes.md](00-instance-modes.md) |
| `runner` | enum `Runner` | Runner presence | MF-6, PR-24 and PR-25 of [03-process.md](03-process.md) |
| `extensions` | list of `Extension` | Extension point contributions, TOML `[[extensions]]` | EX-17 through EX-26 of [09-extensions.md](09-extensions.md) |
| `spawn` | list of `SpawnTemplate` | Spawn templates, TOML `[[spawn]]`, 1.1.0+ | MF-24, PR-41 of [03-process.md](03-process.md) |
| `settings` | list of `SettingDecl` | Settings schemas, TOML `[settings.<name>]`, 1.1.0+ | MF-25, ST-28 of [07-settings.md](07-settings.md) |
| `queries` | list<string> | Read-only app query action names, TOML `queries = [...]`, 1.1.0+ | MF-30 |
| `capabilities` | list of `CapabilityDecl` | Hard-coded capability declarations `{name, resources}`, TOML `[[capabilities]]`, 1.2.0+; 1.3.0 resource records per child | MF-32 to MF-38, MF-39 to MF-58 |

- MF-1: A 1.0.0 manifest holds only the base fields, 1.1.0 adds `spawn`, `settings`, and `queries`, and 1.2.0+ adds `capabilities` with the layout selected by `api`.
- MF-2: Each field keeps the meaning of its owning rule, and this file never redefines it.
- MF-3: `id` is one or more nonempty PM-1 segments joined by `.`, as PM-7 of [13-platform-methods.md](13-platform-methods.md) requires.
- MF-4: `version` is a semantic version string.
- MF-5: `api` names the WIT package id and version as `lattice:app@<semantic version>`.
- MF-6: The package `runner` module is present exactly when `runner` is `wasm`, and absent exactly when it is `none`.
- MF-7: `id` fits `IDIR_MAX_APP_BYTES` of [11-instance-directory.md](11-instance-directory.md), because the directory record carries it.
- MF-20: A host refuses an `api` whose semantic version carries a pre-release identifier, even inside the WR-4 range of [15-wasm-runtime.md](15-wasm-runtime.md).
- MF-24: `[[spawn]]` entries encode as canonical `SpawnTemplate` records of [03-process.md](03-process.md), absent forms an empty list, and the list is sorted byte-wise by `name` with unique names.
- MF-25: `[settings.<name>]` entries encode as canonical `SettingDecl` records of [07-settings.md](07-settings.md), absent forms an empty list, and the list is sorted byte-wise by `name` with unique names.
- MF-26: `spawn` and `settings` are accepted only when `api` is `1.1.0` or newer within major 1; `[ports]` remains rejected until ports capability lands, and `[permissions]` stays rejected in every 1.x version.
- MF-27: A 1.1.0+ manifest with a nonempty `spawn` list grants process capability per WR-68 of [15-wasm-runtime.md](15-wasm-runtime.md), and `[settings.<name>]` declares viewer settings.
- MF-28: The build step converts authored TOML into the canonical record, sorts extensions by point, spawn templates and their env entries by name, settings by name, and queries byte-wise, and writes every default field explicitly.
- MF-30: `queries` holds at most `MAX_MANIFEST_QUERIES` unique action names matching one PM-1 segment of [13-platform-methods.md](13-platform-methods.md), each at most `MAX_METHOD_BYTES`, sorted byte-wise ascending with absent encoded empty.
- MF-31: `queries` is accepted only when `api` is `1.1.0` or newer within major 1, and each listed action routes one-shot worker calls to runner query dispatch per [15-wasm-runtime-host.md](15-wasm-runtime-host.md).
- MF-32: `[[capabilities]]` entries encode as canonical `CapabilityDecl` records `{name: string, resources: list<string>}`, sorted byte-wise by `name` with unique names and at least one resource.
- MF-33: The 1.2.0 known capability name is `fs-read`; 1.3.0 knows only `fs` and `net` per [12-package-manifest-1-3.md](12-package-manifest-1-3.md), and an unknown name or empty list is invalid.
- MF-34: A resource is `project:<relpath-prefix>` where the remainder is empty, `/`, or an optional `/` plus a valid `RelPath` of [04-fs.md](04-fs.md); empty and `/` canonicalize to `project:`, a leading `/` is dropped, and other malformed resources invalidate the manifest.
- MF-35: The build step canonicalizes each resource, sorts resources byte-wise, removes duplicate resources, sorts entries by `name`, and writes `capabilities` after `queries`; canonical records require sorted unique entries and sorted unique resources.
- MF-36: `project:<p>` permits a `RelPath` equal to `<p>` or beneath `<p>/`; `project:` permits every project-relative path, and a string-prefix sibling such as `src2` is never permitted by `project:src`.
- MF-37: `capabilities` is accepted only when `api` is `1.2.0` or newer within major 1, and `[ports]` and `[permissions]` remain rejected in every 1.x version.
- MF-38: Capability resources grant nothing beyond the instance's bound project root and existing confinement; undeclared imports and out-of-prefix calls fail closed per [15-wasm-runtime.md](15-wasm-runtime.md) and [15-wasm-runtime-host.md](15-wasm-runtime-host.md).

## Canonical record
- MF-8: The canonical manifest fields encode in table order as canonical postcard per RPC-35 of [../core/03-rpc.md](../core/03-rpc.md), with the layout selected by `api` version table below, normative byte-for-byte.
| `api` version | Canonical manifest fields in order |
|---|---|
| `1.0.0` | `id`, `version`, `api`, `instance_mode`, `runner`, `extensions` |
| `>=1.1.0`, `<1.2.0` | `id`, `version`, `api`, `instance_mode`, `runner`, `extensions`, `spawn`, `settings`, `queries` |
| `>=1.2.0`, `<1.3.0` | `id`, `version`, `api`, `instance_mode`, `runner`, `extensions`, `spawn`, `settings`, `queries`, `capabilities` (1.2.0 resource records) |
| `>=1.3.0`, `<2.0.0` | `id`, `version`, `api`, `instance_mode`, `runner`, `extensions`, `spawn`, `settings`, `queries`, `capabilities` (1.3.0 resource records per MF-54) |
- MF-29: The 1.0.0, 1.1.0, and 1.2.0 layouts are frozen, so frozen package identifiers and the terminal artifact never change; 1.2.0 uses canonical string resources and 1.3.0 uses structured resources.
- MF-9: Enum `InstanceMode` encodes exactly `0 = pane`, `1 = project`, `2 = worker`.
- MF-10: Enum `Runner` encodes exactly `0 = wasm`, `1 = none`.
- MF-11: Record `Extension` is exactly `{ point: string }`.
- MF-12: Every field of the selected layout is required, including `instance_mode` and `runner`.
- MF-13: The build step writes the IM-2 default `pane` explicitly when the TOML omits `instance_mode`.
- MF-14: `extensions` is sorted byte-wise ascending by `point`.
- MF-22: The build step sorts authored extension points byte-wise, so the extension-order check fails only on input the build step did not produce.
- MF-23: The build step runs the types check after the capability-section check and before every later check of this table.

## Sections by version
| Section | 1.0.0 | 1.1.0 | 1.2.0+ |
|---|---|---|---|
| `[[spawn]]` per [03-process.md](03-process.md) | Invalid | Valid with `spawn` layout | Valid with `spawn` layout |
| `[settings.<name>]` per [07-settings.md](07-settings.md) | Invalid | Valid with `settings` layout | Valid with `settings` layout |
| `queries = [...]` per MF-30 | Invalid | Valid with `queries` layout | Valid with `queries` layout |
| `[[capabilities]]` per MF-32 | Invalid | Invalid | Valid with `capabilities` layout |
| `[ports.<name>]` per [06-ports.md](06-ports.md) | Invalid | Invalid until ports lands | Invalid until ports lands |
| `[permissions]` | Invalid | Invalid | Invalid |
- MF-15: A manifest containing a section invalid for its `api` version is invalid.
- MF-16: Rejecting 1.0.0 capability sections is the frozen fail-closed proof of the ungranted capability path.
- MF-21: The field-set check exempts the section rows above, so the capability-section check reports them.

## Validation
- MF-17: A worker never installs a package whose manifest fails any check of this table.
- MF-18: A deck never loads a viewer from a package whose manifest fails any check of this table.
- MF-19: Validation is fail-closed: the first failed check invalidates the whole package.
| Check | Invalid when | Owning rule |
|---|---|---|
| Field set | Any key or section outside the tables above is present | MF-1, MF-21 |
| Capability sections | A section invalid for the `api` version is present | MF-15, MF-26 |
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
| Spawn section | Any template violates [03-process.md](03-process.md) PR-41 to PR-43 | MF-24, PR-41 |
| Settings section | Any schema violates [07-settings.md](07-settings.md) | MF-25, ST-28 |
| Spawn or settings order | `spawn` or `settings` is unsorted or has duplicate names | MF-24, MF-25 |
| Query list | `queries` violates MF-30 or appears in a 1.0.0 manifest | MF-30, MF-31 |
| Capability declaration | Unknown name, empty resources, or malformed resource syntax; 1.3.0 rules in the child | MF-32 to MF-34, MF-39 to MF-58 |
| Capability order | `capabilities` or its resources are unsorted or duplicate | MF-35 |

## Open questions
- TBD: when the TOML omits `runner`, does the build step write `wasm` or refuse the manifest?
- TBD: which manifest fields and capability schemas does `1.4.0` add for `ports`, `effects`, and `app-state` `fs` scopes?
