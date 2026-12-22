# Workspace state

Status: draft
Owns: worker-owned workspace, session, tab, and pane-placement state plus workspace action semantics.

Abstract: the worker is the sole owner of shared workspace state, and every session belongs to one project of [14-project.md](14-project.md). Decks render confirmed replicas and send workspace intents as RPC calls under [13-platform-methods.md](13-platform-methods.md) and [14-workspace-rpc.md](14-workspace-rpc.md); device-local focus and scroll never enter this state. The first contract slice supports one or more sessions containing ordered tabs and flat ordered pane placements; split geometry and advanced rearrangement are explicitly deferred.

```mermaid
flowchart TB
    deck["deck replica + intents"] -->|rpc actions| worker["worker workspace owner"]
    worker -->|sync stream /workspace| deck
```

## State stream

- WSPC-1: Every worker owns exactly one workspace stream named `/workspace`.
- WSPC-2: The stream state is a typed tree of ordered sessions; list order is display order.
- WSPC-3: The worker is the sole writer, and deck writes do not exist.
- WSPC-4: Snapshot, delta, resume, boundedness, and corruption handling follow [../core/04-sync-protocol.md](../core/04-sync-protocol.md).
- WSPC-5: Workspace state never contains focus, scroll position, device panel widths, secrets, process output, or app state.
- WSPC-42: Workspace state is durable on the worker and survives `latticed` restart per [14-workspace-store.md](14-workspace-store.md).
- WSPC-19: `hello` for `/workspace` carries `schema_version` 1 per [../core/04-sync-state.md](../core/04-sync-state.md).

## Schema

The root is a primitive `object` node of type `workspace`; all nodes are primitive types of [../core/04-sync-state.md](../core/04-sync-state.md), with no domain types in v1. Object type names are schema identifiers under SP-94.

| Object type | Fields |
|---|---|
| `workspace` (root) | `sessions`: list of `session` objects |
| `session` | `id`: string, `project`: string, `title`: string, `tabs`: list of `tab` objects |
| `tab` | `id`: string, `title`: string, `placements`: list of `placement` objects |
| `placement` | `id`: string, `instance`: string, `surface`: string |

- WSPC-20: Every field in the schema table is required, and `clear` of any of them is corruption per sync rules.
- WSPC-21: No optional fields exist in schema version 1; additions append as optional fields in a later schema version.
- WSPC-40: Schema version 1 is unreleased and is edited in place without a version bump until the first release.
- WSPC-41: The `Session.project` edit changes the v1 `workspace.session.create` request bytes; `lattice-workspace` implements that request.
- WSPC-22: `id` values are unique within their record type in one workspace.
- WSPC-23: `title` values are display strings and may be empty.
- WSPC-24: `Placement.instance` is the `iid` key of a record in the worker's `/instances` directory stream of [11-instance-directory.md](11-instance-directory.md).
- WSPC-25: The application id of a placement is resolved only through the referenced `/instances` directory record; workspace state never duplicates directory metadata.
- WSPC-26: `Placement.surface` is a bounded surface name string.
- WSPC-36: `Session.project` is the id of a record in the worker's `/projects` stream of [14-project.md](14-project.md).
- WSPC-37: No v1 action changes the `project` of an existing session.
- WSPC-6: Session, tab, and placement `id` values are opaque bounded worker-allocated strings, while `instance` values carry exactly the `iid` encoding owned by [11-instance-directory.md](11-instance-directory.md).
- WSPC-7: `surface` is `main` in the first slice; extension surfaces follow their own contracts and do not use workspace placements.
- WSPC-8: A placement is an attachment to an existing instance and never the instance itself.
- WSPC-35: One instance may attach in several tabs at once, while `(tab, instance)` uniqueness forbids only a second attachment to the same tab.
- WSPC-9: A placement may reference a worker, project, or pane mode instance; lifecycle consequences follow [00-instance-modes.md](00-instance-modes.md).
- WSPC-10: The first layout model is a flat ordered placement list per tab; split trees, resize geometry, move operations, and cross-tab moves are not part of this slice.
- TBD: what domain type and schema represent split geometry when split layout enters scope?

## Bounds

All bounds are per [../core/04-sync-state.md](../core/04-sync-state.md) constants where they apply; this stream adds:

| Constant | Meaning | Value |
|---|---|---|
| `WSPC_MAX_SESSIONS` | max sessions in the workspace | code const |
| `WSPC_MAX_TABS` | max tabs per session | code const |
| `WSPC_MAX_PLACEMENTS` | max placements per tab | code const |
| `WSPC_MAX_TITLE_BYTES` | max bytes of any `title` | code const |
| `WSPC_MAX_ID_BYTES` | max bytes of any `id` or `instance` | code const |
| `WSPC_MAX_SURFACE_BYTES` | max bytes of `surface` | code const |

- WSPC-27: The worker trims or rejects actions so the tree always stays within these bounds, per the owner-trimming rule of sync.
- WSPC-28: `WSPC_MAX_ID_BYTES` is at least 32 bytes so it covers the `iid` and `project` encodings of ID-25 in [11-instance-directory.md](11-instance-directory.md).

## Whole-tree validation

- WSPC-29: The `/workspace` schema registry maps schema version 1 to the whole-tree validator table below per SP-116 of [../core/04-sync-state.md](../core/04-sync-state.md).

| Check | Rule |
|---|---|
| root | object type `workspace` |
| list elements | exact object types `session`, `tab`, `placement` at their schema positions |
| fields | all required, exact primitive kinds of the schema table |
| ids | unique within their record type across one workspace |
| attachments | `(tab, instance)` pairs unique across one workspace |
| `instance` | valid `iid` encoding per ID-25 of [11-instance-directory.md](11-instance-directory.md) |
| `project` | valid project id encoding per ID-25 of [11-instance-directory.md](11-instance-directory.md) |
| `surface` | exactly `main` in schema version 1 |
| bounds | every constant of the bounds table holds |

- WSPC-30: The validator never checks that `Placement.instance` exists in `/instances`, because SP-120 makes validation a pure function of one tree.
- WSPC-31: Workspace owner action validation enforces `Placement.instance` existence in `/instances` at write time, while sync validation enforces encoding and shape only.
- WSPC-38: Workspace owner action validation enforces `Session.project` existence in `/projects` at write time, while sync validation enforces its encoding only.
- WSPC-32: When the directory record of a placement's instance is absent or `failed`, the deck keeps rendering the placement as an absent or failed surface and never drops it, except for worker placement removal per WSPC-43.

## RPC actions

- WSPC-11: The worker validates referenced projects, sessions, tabs, placements, and instances before applying an action.
- WSPC-12: A successful action is authoritative only after the corresponding confirmed workspace delta or snapshot reaches the deck.
- WSPC-13: `placement.attach` never creates an instance; app creation and attach intent resolution are separate app-runtime behavior.
- WSPC-14: `placement.detach` removes only the placement; instance lifecycle consequences follow [00-instance-modes.md](00-instance-modes.md).
- WSPC-15: Split, move, resize, and cross-tab placement moves are deferred beyond the current slice.
- WSPC-47: `workspace.session.rename` and `workspace.tab.rename` update only display `title` within `WSPC_MAX_TITLE_BYTES`, leaving `id`, `Session.project`, children, instances, and instance paths untouched.
- WSPC-48: `workspace.tab.close` removes the tab and all its placements from its parent session, leaving that session in place even when empty per WSPC-46.
- WSPC-51: `workspace.tab.kill` removes the tab as `workspace.tab.close` does, and ends the pane-mode instances left unattached with the `kill` of PR-31 of [03-process.md](03-process.md) instead of `close`.
- WSPC-49: `workspace.session.kill` removes the session and all its tabs and placements from `/workspace`.
- WSPC-50: Placements removed by `workspace.tab.close`, `workspace.tab.kill`, or `workspace.session.kill` detach per [00-instance-modes.md](00-instance-modes.md), closing unattached pane-mode instances while leaving project-mode, worker-mode, and still-attached instances running.
- WSPC-33: Action validation uses the `/instances` and `/projects` state observed at the worker's serialized workspace-action arbitration point.
- WSPC-39: `placement.attach` rejects a pane-mode instance whose directory `project` differs from the `project` of the target tab's session.
- WSPC-34: An instance may close or fail immediately after a successful attach, and the placement renders absent or failed per WSPC-32.
- WSPC-43: When a pane-mode instance finishes per PR-33 of [03-process.md](03-process.md) or completes close or kill per PR-6 and PR-31 of [03-process.md](03-process.md), the worker removes every placement referencing its `iid` from `/workspace`.
- WSPC-44: The placement removals of WSPC-43 are committed in one atomic workspace-owner delta batch, not a deck RPC action, so no partial placement removal is ever published.
- WSPC-45: A failed instance stays in `/instances` and keeps its placements rendered failed per WSPC-32, because placement pruning applies only to finish, close, or kill removal.
- WSPC-46: Removing the last placement by WSPC-43 leaves its session and tab in place, and no session or tab deletion follows automatically.

## PoC subset

- WSPC-16: The first PoC needs only one worker, one session, one tab, and one visible placement, but the schema does not hard-code that cardinality.
- WSPC-17: Active tab, active worker, focus, and scroll position remain device-local even when only one tab exists.
- WSPC-18: The deck may render empty workspace states before any session exists.

## Open questions

- TBD: may a session be moved to another project, and what happens to its instances?
- TBD: may a project-mode instance of one project attach in a session of another project?
