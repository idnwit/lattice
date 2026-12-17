# Package manifest 1.3.0 capability resources

Status: draft
Owns: 1.3.0 manifest capability resource records, authored TOML syntax, canonicalization, validation errors, and the frozen 1.0 through 1.2 layouts.

Abstract: this child of [12-package-manifest.md](12-package-manifest.md) defines structured capability resources for 1.3.0 manifests. The 1.0.0, 1.1.0, and 1.2.0 canonical manifest layouts and package identifiers stay frozen. The permission semantics of the records live in [15-wasm-runtime-capabilities.md](15-wasm-runtime-capabilities.md).

## TOML syntax 1.3.0
```toml
[[capabilities]]
name = "fs"
resources = [
  { level = "project", target = "src", access = "read-write" },
  { level = "global", target = "/var/data", access = "read" },
]

[[capabilities]]
name = "net"
resources = [
  { level = "global", target = "127.0.0.1:443", access = "read-write" },
]
```
- MF-39: A 1.3.0 manifest uses the same ten manifest fields in order and replaces each capability resource string with a `{level, target, access}` table.
- MF-40: A 1.3.0 capability name is only `fs` or `net`, and `fs-read` is valid only in 1.2.0 manifests.
- MF-41: Each resource table has exactly the keys `level`, `target`, and `access`, and any other key is an unknown field.
- MF-42: Authored `level` is exactly `project` or `global`, and authored `access` is exactly `read`, `write`, or `read-write`.
- MF-43: A 1.3.0 resource written as a string is a mistyped field, and a 1.2.0 resource written as a table is a mistyped field.
- MF-44: An `fs` project target canonicalizes by dropping at most one leading and one trailing `/`, then validating a `RelPath`; a target of only slashes other than `/` is invalid.
- MF-45: The build step trims a trailing `/` from an `fs` global target, and the canonical target starts with `/`, is not `/`, and has no empty, `.`, or `..` segment, trailing slash, or NUL.
- MF-46: A `net` target must parse as a canonical `host:port` with port in `1..=65535` and canonical host spelling.
- MF-47: The build step canonicalizes each target, sorts and deduplicates resources by `(level, target, access)`, and sorts capabilities by name.
- MF-48: A capability with an empty resource list or more than `MAX_CAPABILITY_RESOURCES` resources is invalid.
- MF-49: A manifest with a resource for the wrong capability, malformed target, or unknown capability name invalidates the whole package fail-closed.
- MF-50: `[permissions]`, `[ports]`, and other undeclared sections remain invalid in 1.3.0 manifests.

## Canonical layout 1.3.0
- MF-51: The 1.3.0 canonical manifest fields are `id`, `version`, `api`, `instance_mode`, `runner`, `extensions`, `spawn`, `settings`, `queries`, `capabilities` in that order.
- MF-52: The 1.0.0, 1.1.0, and 1.2.0 layouts stay byte-for-byte and identifier-for-identifier frozen.
- MF-53: A 1.2.0 canonical capability declaration is exactly `{name: string, resources: list<string>}`, with each resource canonical `project:<prefix>`.
- MF-54: A 1.3.0 canonical capability declaration is exactly `{name: string, resources: list<CapabilityResource>}`.
- MF-55: A 1.3.0 canonical `CapabilityResource` is exactly `{level: ResourceLevel, target: string, access: AccessMode}` in that field order.
- MF-56: `ResourceLevel` encodes exactly `0 = project`, `1 = global`, and `AccessMode` encodes exactly `0 = read`, `1 = write`, `2 = read-write`.
- MF-57: The package decoder selects the 1.0.0, 1.1.0, 1.2.0, or 1.3.0 layout from the `api` version and rejects non-canonical bytes before validation.
- MF-58: Capability records in a canonical manifest require sorted unique names and sorted unique resources, and duplicate or unsorted records fail validation.

## Validation
| Failure | Build error | Package error |
|---|---|---|
| Unknown resource key | `unknown_field` | n/a |
| String or table in the wrong version syntax | `invalid_field` | n/a |
| Unknown capability name or empty list | n/a | `package.invalid_capability` |
| Malformed or noncanonical target | `package.invalid_resource` | `package.invalid_resource` |
| Unsorted or duplicate resources | n/a | `package.unsorted_resources` or `package.duplicate_resource` |
| Unsorted or duplicate capabilities | n/a | `package.unsorted_capabilities` or `package.duplicate_capability` |

## Open questions
- TBD: should a later 1.x version accept `fs-read` as an alias of `fs` with read-only resources?
