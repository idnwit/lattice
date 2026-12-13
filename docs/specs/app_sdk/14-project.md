# Project records

Status: draft
Owns: worker-owned project records, project identity, the `/projects` stream, and project action semantics.

Abstract: a project is a name plus a folder on one worker, and the worker is the sole owner of its project records. Every session lives inside exactly one project, and a pane-mode instance created in a session binds that session's project. Decks read projects from the `/projects` sync stream and create them through RPC actions. File access beneath the project folder follows [04-fs.md](04-fs.md).

```mermaid
flowchart TB
    worker["worker"] --> project["project {id, name, folder}"]
    project --> session["session"] --> tab["tab"] --> placement["pane placement"]
    placement -.->|attaches| instance["app instance bound to the project"]
```

## Hierarchy

- PJ-1: The workspace hierarchy is worker, project, session, tab, then pane placement.
- PJ-2: A project belongs to exactly one worker.
- PJ-3: Session membership in a project is owned by WSPC-36 of [14-workspace.md](14-workspace.md) and rule 2 of [../core/05-ui-model.md](../core/05-ui-model.md).
- PJ-5: A pane-mode instance created in a session binds that session's project, per IR-22 of [00-instance-rpc.md](00-instance-rpc.md).
- PJ-6: The project `folder` is the project root per FS-7 of [04-fs.md](04-fs.md).
- PJ-7: A process of a project-bound instance starts in the project folder by default, per PR-10 of [03-process.md](03-process.md).

## State stream

- PJ-8: Every worker owns exactly one project stream named `/projects`.
- PJ-9: The stream state is a map keyed by project id.
- PJ-10: The worker is the sole writer, and deck writes do not exist.
- PJ-11: Snapshot, delta, resume, boundedness, and corruption handling follow [../core/04-sync-protocol.md](../core/04-sync-protocol.md).
- PJ-12: `hello` for `/projects` carries `schema_version` 1 per [../core/04-sync-state.md](../core/04-sync-state.md).
- PJ-13: Project records are durable on the worker and survive `latticed` restart.
- PJ-37: The worker keeps every project record in one store file named `PRJ_STORE_FILE` in its data dir of [../core/07-pairing-config.md](../core/07-pairing-config.md).
- PJ-38: Every store write is atomic in the PAIR-18 way: a temporary file in the same directory, fully written, then renamed over the old file.
- PJ-39: The worker publishes a `/projects` delta only after the store write that holds it succeeded.
- PJ-40: A failed store write fails the action and leaves both the store and `/projects` unchanged.
- PJ-41: After a `latticed` restart, the worker loads the store and serves `/projects` by snapshot under a fresh incarnation per SP-123 of [../core/04-sync-resume.md](../core/04-sync-resume.md).
- PJ-42: A store file that fails to parse or fails the whole-tree validation below stops `latticed` at start, and the worker never silently discards it.
- PJ-43: An absent store file is an empty project map.
- PJ-44: `latticed` reads at most `PRJ_STORE_MAX_BYTES` of the store file, and a larger file stops it at start like PJ-42.
- PJ-14: Decks list projects only by replicating `/projects`, so no list method exists.
- PJ-15: Reads use the stream because a confirmed replica is the single read path, as for `/workspace`.

## Record

The root is a primitive `map` node whose keys are project ids and whose values are objects of type `project`. All nodes are primitive types of [../core/04-sync-state.md](../core/04-sync-state.md), with no domain types in v1.

| Field | Type | Meaning |
|---|---|---|
| `name` | string | Display name |
| `folder` | string | Canonical absolute path of the project folder on the worker |

- PJ-16: The map key is the project id, and the record object never duplicates it.
- PJ-17: Both fields are required, and `clear` of either is corruption per sync rules.
- PJ-18: A project id is 16 opaque worker-allocated raw bytes.
- PJ-35: A project id travels on the wire in the ID-25 encoding of [11-instance-directory.md](11-instance-directory.md).
- PJ-36: The project-mode scope key of ID-36 of [11-instance-directory.md](11-instance-directory.md) is the 16 raw bytes of the project id, never its hex encoding.
- PJ-19: A project id is unique among the project records of one worker.
- PJ-20: A project id never changes during the life of its record.
- PJ-21: `folder` holds the canonical form defined by FS-8 of [04-fs.md](04-fs.md).
- PJ-22: `/projects` is a platform stream for deck chrome, and app capability APIs never expose `folder`, per FS-2 of [04-fs.md](04-fs.md).

## Bounds

| Constant | Meaning | Value |
|---|---|---|
| `PRJ_MAX_PROJECTS` | max records in the `/projects` map | code const |
| `PRJ_MAX_NAME_BYTES` | max bytes of `name` | code const |
| `PRJ_MAX_FOLDER_BYTES` | max bytes of `folder` | code const |
| `PRJ_STORE_FILE` | filename of the project store in the worker data dir | code const |
| `PRJ_STORE_MAX_BYTES` | max bytes of the store file; holds `PRJ_MAX_PROJECTS` records at their field bounds | code const |

- PJ-23: The worker rejects actions so the map always stays within these bounds.

## Whole-tree validation

- PJ-24: The `/projects` schema registry maps schema version 1 to the validator table below per SP-116 of [../core/04-sync-state.md](../core/04-sync-state.md).

| Check | Rule |
|---|---|
| root | primitive `map` node |
| keys | each a valid project id per ID-25 of [11-instance-directory.md](11-instance-directory.md) |
| values | object type `project` |
| fields | both required, exact primitive kinds of the record table |
| `folder` | an absolute path, checked textually |
| bounds | every constant of the bounds table holds |

- PJ-25: The validator never inspects the folder on disk, because SP-120 makes validation a pure function of one tree.

## Actions

Method names use the `project` namespace of [13-platform-methods.md](13-platform-methods.md), and exact schemas live in [14-project-rpc.md](14-project-rpc.md).

- PJ-26: `project.create` creates one project record from a name and a folder.
- PJ-27: The worker allocates the id of the new project.
- PJ-28: `project.create` requires `folder` to be an absolute path naming an existing directory.
- PJ-29: Existence is required because the canonical form of FS-8 resolves an existing path.
- PJ-30: `project.create` never creates, moves, or changes the folder on disk.
- PJ-31: `project.create` refuses a folder outside the configured worker roots of FS-10 of [04-fs.md](04-fs.md).
- TBD: where are the configured worker roots of FS-10 set, and what is their default? Until this is decided, PJ-31 refuses every folder and gates R6.
- PJ-32: A successful create is authoritative only after the confirmed `/projects` delta reaches the deck.
- PJ-33: A new project starts reconciliation of its project-mode instances per IM-29 of [00-instance-modes.md](00-instance-modes.md).
- PJ-34: v1 defines no project rename or removal action.

## Open questions

- TBD: which project and session screens, copy, and layout apply? They wait for the owner's pending mockup choice.
- TBD: may `name` be empty, must names be unique per worker, and which characters are allowed?
- TBD: may two project folders be equal or overlap, and may a later version create a missing folder?
- TBD: what happens to a project whose folder vanishes or is replaced after creation?
- TBD: how does a folder path that is not valid UTF-8 travel in a string field?
- TBD: in which order does a deck display projects?
- TBD: what do project rename and removal do to the project's sessions and instances (R8)?
- TBD: does a worker create a default project during pairing?
