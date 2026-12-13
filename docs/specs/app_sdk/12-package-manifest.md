# Package manifest

Status: draft
Owns: the v1 package manifest field set and its fail-closed validation.

Abstract: every package carries exactly one manifest per [12-package-provisioning.md](12-package-provisioning.md). This child fixes which fields a v1 manifest may hold and which checks make a package invalid. Field semantics stay in their owning specs; this file only names them and links. Any capability section is invalid in v1 because no capability import exists per WR-20 of [15-wasm-runtime.md](15-wasm-runtime.md).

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

| Field | Type | Meaning | Owning rule |
|---|---|---|---|
| `id` | string | Application id | MF-3, PP-4 of [12-package-provisioning.md](12-package-provisioning.md) |
| `version` | string | Application version, a semantic version | MF-4, PP-19 of [12-package-provisioning.md](12-package-provisioning.md) |
| `api` | string | WIT package id and version | PP-25 of [12-package-provisioning.md](12-package-provisioning.md), WR-4 of [15-wasm-runtime.md](15-wasm-runtime.md) |
| `instance_mode` | string | `pane`, `project`, or `worker` | IM-1 and IM-2 of [00-instance-modes.md](00-instance-modes.md) |
| `runner` | string | `wasm` or `none` | MF-6, PR-24 and PR-25 of [03-process.md](03-process.md) |
| `[[extensions]]` | array of tables | Extension point contributions | EX-17 through EX-26 of [09-extensions.md](09-extensions.md) |

- MF-1: A v1 manifest declares its fields from the table above.
- MF-2: Each field keeps the meaning of its owning rule, and this file never redefines it.
- MF-3: `id` is one or more nonempty PM-1 segments joined by `.`, as PM-7 of [13-platform-methods.md](13-platform-methods.md) requires.
- MF-4: `version` is a semantic version string.
- MF-5: `api` names the WIT package id and version as `lattice:app@<semantic version>`.
- MF-6: `runner = "wasm"` means the package carries a runner module, and `runner = "none"` means it carries none.
- MF-7: `id` fits `IDIR_MAX_APP_BYTES` of [11-instance-directory.md](11-instance-directory.md), because the directory record carries it.

## Sections invalid in v1

| Section | Reason |
|---|---|
| `[[spawn]]` per [03-process.md](03-process.md) | Process capability absent per WR-20 |
| `[settings.<name>]` per [07-settings.md](07-settings.md) | Settings capability absent per WR-20 |
| `[ports.<name>]` per [06-ports.md](06-ports.md) | Ports capability absent per WR-20 |
| `[permissions]` | No grant exists to request per WR-19 and WR-21 |

- MF-8: A manifest containing any section of this table is invalid.
- MF-9: Rejecting these sections is the v1 proof of the fail-closed grant path.

## Validation

- MF-10: A worker never installs a package whose manifest fails any check of this table.
- MF-11: A deck never loads a viewer from a package whose manifest fails any check of this table.
- MF-12: Validation is fail-closed: the first failed check invalidates the whole package.

| Check | Invalid when | Owning rule |
|---|---|---|
| Capability sections | Any section of the invalid-section table is present | MF-8 |
| `id` | Missing, malformed, or over its bound | MF-3, MF-7 |
| `version` | Missing or not a semantic version | MF-4 |
| `api` | Missing, malformed, or outside the accepted range | MF-5, WR-4 |
| `instance_mode` | Outside the vocabulary | IM-1 |
| Scoped mode | `project` or `worker` with `runner = "none"` | IM-4 |
| Runner module | `runner = "wasm"` without a runner module, or `runner = "none"` with one | MF-6 |
| Extension point | `point` names an unknown point | EX-19 |
| Duplicate extension | Two entries name one point | EX-23 |
| Viewer-only extensions | `runner = "none"` with any `[[extensions]]` entry | EX-26 |
| Mode change | The application id already exists with another instance mode | PP-6 |

## Open questions

- TBD: is `runner` required, or does an absent `runner` mean `wasm`?
- TBD: are keys outside the field table, such as `name`, `kinds`, `[params]`, or `[limits]`, invalid or ignored in v1?
- TBD: which manifest fields does a later version add for capabilities, and how are they granted?
