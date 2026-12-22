# Capability resources and permissions

Status: draft
Owns: typed capability resource declarations, global and project levels, access modes including filesystem `statvfs`, and fail-closed permission-wrapper enforcement for `fs` and `net`.

Abstract: every 1.3.0+ capability call passes through a permission wrapper over declared manifest resources. A resource fixes a level, a target, and an access mode. The wrapper re-evaluates the policy on every operation and fails closed with `denied` when no resource matches.

```mermaid
flowchart LR
    app["guest capability call"] --> wrapper["permission wrapper"]
    wrapper --> policy{"declared resources match level, target, access?"}
    policy -- "no" --> denied["typed denied error"]
    policy -- "yes" --> raw["raw confined provider"]
```

## Resource record
| Field | Type | Meaning |
|---|---|---|
| `level` | enum `project`, `global` | Authorization scope and target namespace |
| `target` | string | Canonical capability target |
| `access` | enum `read`, `write`, `read-write`, `statvfs` | Permitted operation directions |
| `name` | capability name | `fs` or `net` for 1.3.0+ manifests |

- PERM-1: A canonical capability resource is the tuple `{level, target, access}` encoded in that field order.
- PERM-2: Levels are the closed enum `project` and `global`.
- PERM-3: Access modes are the closed enum `read`, `write`, `read-write`, and `statvfs`.
- PERM-4: Access `read` permits read directions only, `write` permits write directions only, `read-write` permits both, and `statvfs` permits `statvfs` filesystem calls only per FS-70 of [04-fs-async.md](04-fs-async.md).
- PERM-5: A project-level resource applies only to an instance with a bound project, and a global-level resource applies without a project binding.
- PERM-6: A project-level filesystem target is a canonical `RelPath` prefix, and a global-level filesystem target is a canonical absolute host path prefix; the root prefix `/` is valid only with access `statvfs`.
- PERM-7: A network target is an exact canonical `host:port` pair at either level.
- PERM-8: Resource declarations are canonical records with a nonempty, sorted, unique list per capability.

## Matching
- PERM-9: A request with a leading `/` selects the global filesystem namespace, and every other filesystem request selects the project namespace.
- PERM-10: A filesystem prefix permits its exact path and paths starting with the prefix plus `/`, and never a sibling string prefix; the root prefix `/` matches every canonical absolute path.
- PERM-11: A filesystem authorization selects the longest granted prefix that satisfies the operation access and level.
- PERM-12: A network request canonicalizes its host and requires an exact canonical host and port match to a granted target.
- PERM-13: A network connect requires any granted access, stream reads require `read`, and stream writes or shutdown require `write`.
- PERM-14: Multiple resources are additive, and one matching resource with sufficient access permits the operation.
- PERM-15: A malformed filesystem path or a missing project binding is refused with `denied`.
- PERM-16: A malformed network host or port is refused with `invalid-target`.
- PERM-17: A `statvfs` call requires a matching resource with access `statvfs` at the path's level and prefix; additive matching per PERM-14 still applies across resources.

## Wrapper enforcement
- PERM-18: The permission wrapper checks every metadata operation, handle open, and handle operation against the declared resources.
- PERM-19: An open handle records its request path and open mode, and every later handle operation rechecks the resource access before touching the provider.
- PERM-20: A handle permits only directions allowed by both its open mode and the matched resource access.
- PERM-21: The wrapper is the only path from the engine to a raw provider and never exposes ambient authority.
- PERM-22: A raw provider receives only an authorized scope root and relative path and rechecks root identity, anchored confinement, symlink state, and denied objects using directory-relative syscalls on every call and handle operation.
- PERM-23: A 1.3.0 filesystem scope root must exist as a canonical directory or exact regular-file target without symlink components, except the leading `/proc/self` of FS-73.
- PERM-24: A handle supports one in-flight operation, and a concurrent operation on the same handle fails closed with `denied`.
- PERM-25: A canceled operation drops its in-flight handle state, and later operations on that handle fail closed with `denied`.
- PERM-26: Permission failures return the capability's typed error and never charge a runner failure count or trigger recovery.
- PERM-27: The engine grants `fs` and `net` interfaces only to built-in trusted 1.3.0+ packages that declare a nonempty resource list for that capability, and worker host wiring instantiates per-instance permission wrappers from those manifest resources.
- PERM-28: A zero-length handle read still validates its access mode and single in-flight handle slot before returning an empty list.
- PERM-29: A 1.2.0 package keeps the frozen `fs-read` capability name and project-only resources.

## Constants
| Constant | Meaning | Value |
|---|---|---|
| `CAPABILITY_TARGET_MAX_BYTES` | Largest declared target text | code const |
| `MAX_CAPABILITY_RESOURCES` | Largest resource list per capability | code const |
| `MAX_TRANSFER_CHUNK_BYTES` | Largest single read or write chunk | code const |
| `WRITE_MAX_BYTES` | Largest atomic write payload | code const |
| `MAX_OPEN_HANDLES` | Largest live handles per instance | code const |

## Invariants
- PERM-30: No capability operation reaches a raw provider without a passing policy check (PERM-18).
- PERM-31: No request matches a sibling prefix or an undeclared level (PERM-10, PERM-12).
- PERM-32: No declared access grants a direction outside its mode (PERM-4).

## Open questions
- TBD: when third-party signed packages ship, which manifest review or user-consent flow approves new resource declarations?
