# Capability resources and permissions

Status: draft
Owns: typed capability resource declarations, global and project levels, read and write access modes, and fail-closed permission-wrapper enforcement for `fs` and `net`.

Abstract: every 1.3.0 capability call passes through a permission wrapper over declared manifest resources. A resource fixes a level, a target, and an access mode. The wrapper re-evaluates the policy on every operation and fails closed with `denied` when no resource matches.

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
| `access` | enum `read`, `write`, `read-write` | Permitted operation directions |
| `name` | capability name | `fs` or `net` for 1.3.0 manifests |

- PERM-1: A canonical capability resource is the tuple `{level, target, access}` encoded in that field order.
- PERM-2: Levels are the closed enum `project` and `global`.
- PERM-3: Access modes are the closed enum `read`, `write`, and `read-write`.
- PERM-4: Access `read` permits read directions only, `write` permits write directions only, and `read-write` permits both.
- PERM-5: A project-level resource applies only to an instance with a bound project, and a global-level resource applies without a project binding.
- PERM-6: A project-level filesystem target is a canonical `RelPath` prefix, and a global-level filesystem target is a canonical absolute host path prefix.
- PERM-7: A network target is an exact canonical `host:port` pair at either level.
- PERM-8: Resource declarations are canonical records with a nonempty, sorted, unique list per capability.

## Matching
- PERM-9: A request with a leading `/` selects the global filesystem namespace, and every other filesystem request selects the project namespace.
- PERM-10: A filesystem prefix permits its exact path and paths starting with the prefix plus `/`, and never a sibling string prefix.
- PERM-11: A filesystem authorization selects the longest granted prefix that satisfies the operation access and level.
- PERM-12: A network request canonicalizes its host and requires an exact canonical host and port match to a granted target.
- PERM-13: A network connect requires any granted access, stream reads require `read`, and stream writes or shutdown require `write`.
- PERM-14: Multiple resources are additive, and one matching resource with sufficient access permits the operation.
- PERM-15: A malformed filesystem path or a missing project binding is refused with `denied`.
- PERM-16: A malformed network host or port is refused with `invalid-target`.

## Wrapper enforcement
- PERM-17: The permission wrapper checks every metadata operation, handle open, and handle operation against the declared resources.
- PERM-18: An open handle records its request path and open mode, and every later handle operation rechecks the resource access before touching the provider.
- PERM-19: A handle permits only directions allowed by both its open mode and the matched resource access.
- PERM-20: The wrapper is the only path from the engine to a raw provider and never exposes ambient authority.
- PERM-21: A raw provider receives only an authorized scope root and relative path and rechecks root identity, anchored confinement, symlink state, and denied objects using directory-relative syscalls on every call and handle operation.
- PERM-22: A 1.3.0 filesystem scope root must exist as a canonical directory or exact regular-file target without symlink components.
- PERM-23: A handle supports one in-flight operation, and a concurrent operation on the same handle fails closed with `denied`.
- PERM-24: A canceled operation drops its in-flight handle state, and later operations on that handle fail closed with `denied`.
- PERM-25: Permission failures return the capability's typed error and never charge a runner failure count or trigger recovery.
- PERM-26: The engine grants `fs` and `net` interfaces only to built-in trusted 1.3.0 packages that declare a nonempty resource list for that capability, and worker host wiring instantiates per-instance permission wrappers from those manifest resources.
- PERM-27: A zero-length handle read still validates its access mode and single in-flight handle slot before returning an empty list.
- PERM-28: A 1.2.0 package keeps the frozen `fs-read` capability name and project-only resources.

## Constants
| Constant | Meaning | Value |
|---|---|---|
| `CAPABILITY_TARGET_MAX_BYTES` | Largest declared target text | code const |
| `MAX_CAPABILITY_RESOURCES` | Largest resource list per capability | code const |
| `MAX_TRANSFER_CHUNK_BYTES` | Largest single read or write chunk | code const |
| `WRITE_MAX_BYTES` | Largest atomic write payload | code const |
| `MAX_OPEN_HANDLES` | Largest live handles per instance | code const |

## Invariants
- PERM-29: No capability operation reaches a raw provider without a passing policy check (PERM-17).
- PERM-30: No request matches a sibling prefix or an undeclared level (PERM-10, PERM-12).
- PERM-31: No declared access grants a direction outside its mode (PERM-4).

## Open questions
- TBD: when third-party signed packages ship, which manifest review or user-consent flow approves new resource declarations?
