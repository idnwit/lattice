# Instance directory

Status: draft
Owns: the platform-owned worker instance metadata stream and the deck subscription policy used to discover extension-only instances.

Abstract: the worker publishes one instance directory so a deck can learn instance identity, mode, binding, lifecycle phase, package, and declared extension points without inferring instances from workspace placements. The directory is metadata, not app state; replication follows [../core/04-sync-protocol.md](../core/04-sync-protocol.md).

```mermaid
flowchart LR
    worker["worker instance registry"] --> stream["/instances sync stream"] --> deck["deck directory replica"]
    deck --> viewers["extension-only viewer attachments"]
```

## Directory stream

- ID-1: Every worker owns exactly one instance-directory stream named `/instances`.
- ID-2: The stream state is a map keyed by instance id.
- ID-3: The worker is the sole writer, and deck writes do not exist.
- ID-4: Stream resume, snapshot, and boundedness follow [../core/04-sync-protocol.md](../core/04-sync-protocol.md).
- ID-5: Removing an instance removes its directory entry in the same stream state.
- ID-20: `hello` for `/instances` carries `schema_version` 1 per [../core/04-sync-state.md](../core/04-sync-state.md).

## Instance record

The root is a primitive `map` node whose keys are instance ids and whose values are objects of type `instance`; all nodes are primitive types of [../core/04-sync-state.md](../core/04-sync-state.md), with no domain types in v1. Object type names are schema identifiers under SP-94.

| Field | Type | Required | Meaning |
|---|---|---|---|
| `app` | string | required | Application id |
| `package` | string | required | Opaque identifier of the package selected by the worker |
| `mode` | string | required | Instance mode per the vocabulary of [00-instance-modes.md](00-instance-modes.md) |
| `project` | string | optional | Project id of [14-project.md](14-project.md) for project-bound instances, otherwise cleared |
| `phase` | string | required | Lifecycle phase per the vocabulary of [03-process.md](03-process.md) |
| `params` | string | required | Canonical encoded create parameters, empty string when absent |
| `extension_points` | list of string | required | Sorted declared extension point names from the manifest |

- ID-21: The map key is the instance id `iid`; the record object never duplicates it.
- ID-23: `project` is the only optional field and is removed only by `clear` per the replacement rules of [../core/04-sync-state.md](../core/04-sync-state.md).
- ID-6: Instance and project identifiers in this stream are the same values that [10-focus-composition.md](10-focus-composition.md) references opaquely.
- ID-7: Directory records never contain absolute worker paths, secrets, process output, or app state.
- ID-8: A record is present while the instance exists, including `failed` and `closing` phases.
- ID-9: Placement facts never appear in the directory; workspace state owns placements.
- ID-30: In schema version 1 `params` is always the empty string.
- ID-31: The encoding of non-empty create parameters is undefined in schema version 1, so a worker never writes a non-empty `params` in version 1.
- ID-32: The byte bound of `params` is `IDIR_MAX_PARAMS_BYTES` even when later schema versions define a non-empty encoding.

## Identifier encoding

This is an internal wire-format decision, not a product fact.

- ID-25: An `iid` or project id on the wire is exactly 32 lowercase hexadecimal characters (`0-9a-f`), naming 128 bits of worker-allocated id that clients treat as opaque.
- ID-26: Any other string in an id position is corruption per sync rules.
- ID-35: An `iid` stays stable across package update and `latticed` restart per the recovery rules of [11-instance-recovery.md](11-instance-recovery.md).
- ID-36: A scoped `iid` is the first 16 bytes of blake3(`lattice.iid.v1` ‖ u8 `InstanceMode` tag of MF-9 of [12-package-manifest.md](12-package-manifest.md) ‖ u32-LE app id length ‖ app id ‖ u32-LE scope key length ‖ scope key), where the scope key is the 16 raw bytes of the project id per PJ-36 of [14-project.md](14-project.md) in project mode and empty in worker mode.
- ID-37: A package update or `latticed` restart starts `/instances/<iid>/state` under a new stream incarnation per [../core/04-sync-resume.md](../core/04-sync-resume.md), with the R6 state reset of [11-instance-recovery.md](11-instance-recovery.md).

## Whole-tree validation

- ID-34: The `/instances` stream family registers exactly one whole-tree validator per schema version per SP-116 of [../core/04-sync-state.md](../core/04-sync-state.md), selected at `hello` by the carried schema version, and the table below is the schema-version-1 validator.

| Check | Rule |
|---|---|
| root | primitive `map` node |
| keys | each a valid `iid` encoding per ID-25 |
| values | object type `instance` |
| fields | required fields present, `project` optional, exact primitive kinds of the record table |
| `project` | valid project id encoding per ID-25 when present |
| `mode` | in the vocabulary of [00-instance-modes.md](00-instance-modes.md) |
| `phase` | in the vocabulary of [03-process.md](03-process.md) |
| `params` | empty in schema version 1 |
| `extension_points` | byte-wise lexicographically sorted and duplicate-free |
| bounds | every constant of the bounds table holds |

## Instance state streams

- ID-19: Every app instance state stream is named `/instances/<iid>/state`, where `<iid>` is the directory instance id in the encoding of ID-25.
- ID-27: `hello` for `/instances/<iid>/state` carries the `schema_version` defined by the owning app spec; version 1 unless that spec says otherwise.
- ID-28: The root node type and schema of `/instances/<iid>/state` belong to the owning app spec, not to this spec.
- ID-29: A deck learns which app state schema family applies from the directory record's `app` field plus the spec of that application id.

## Bounds

| Constant | Meaning | Value |
|---|---|---|
| `IDIR_MAX_INSTANCES` | max entries in the directory map | code const |
| `IDIR_MAX_APP_BYTES` | max bytes of `app` | code const |
| `IDIR_MAX_PACKAGE_BYTES` | max bytes of `package` | code const |
| `IDIR_MAX_PARAMS_BYTES` | max bytes of `params` | code const |
| `IDIR_MAX_EXTENSION_POINTS` | max entries in `extension_points` | code const |

## Deck subscription

- ID-10: The deck subscribes to `/instances` for the composition-selected worker.
- ID-11: Changing the composition-selected worker may drop the prior subscription after per-worker focus context is preserved.
- ID-12: Directory replication never creates, closes, or restarts an instance.
- ID-13: Directory replication never creates a workspace placement.
- ID-33: A deck rendering workspace placements needs this subscription because application ids resolve only through directory records per [14-workspace.md](14-workspace.md).

## Extension-only viewers

An extension-only viewer is a deck-local viewer attachment created only to evaluate extension fragments.

| Instance mode | Extension-only viewer attachment in v1 |
|---|---|
| `worker` or `project` | Attach while the instance is live and declares extension points |
| `pane` | No extension-only viewer; the focused main-surface viewer evaluates fragments |

- ID-14: Live has the meaning assigned by [10-focus-composition.md](10-focus-composition.md).
- ID-15: An extension-only viewer subscribes to the instance state stream needed to render its declared fragments.
- ID-16: An extension-only viewer never creates a main-surface placement.
- ID-17: The deck detaches an extension-only viewer when the record disappears, the instance stops being live, or the mode-specific attachment condition ends.
- ID-18: Viewer attachment policy is deck-local and never synchronizes back to the worker.
- ID-38: A deck detaches any viewer whose instance has no workspace placement and fails the table above, per ID-17 and ID-18.

## Open questions

- TBD: what encoding carries non-empty create parameters inside a UTF-8 string field, and does it require schema version 2?
- TBD: does the directory include titles, attention counts, or other platform metadata needed by workspace chrome?
- TBD: may decks keep inactive-worker directory subscriptions warm for faster switching?
- TBD: what limits apply to instance count, record size, and extension-only viewer count?
