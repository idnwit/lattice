# Workspace store

Status: draft
Owns: durable storage of `/workspace` sessions, tabs, and pane placements across a `latticed` restart.

Abstract: this child of [14-workspace.md](14-workspace.md) owns how workspace state survives a worker restart. The whole tree persists in one store file under the atomic-write discipline of the project store of [14-project.md](14-project.md), so a restarted worker serves the same sessions, tabs, and placements by snapshot. Instance consequences live in [11-instance-recovery.md](11-instance-recovery.md).

## Store rules

- WST-1: The worker keeps the `/workspace` tree in one store file named `WSPC_STORE_FILE` in its data dir of [../core/07-pairing-config.md](../core/07-pairing-config.md).
- WST-2: Every store write is atomic in the PAIR-18 way, exactly as PJ-38 of [14-project.md](14-project.md).
- WST-3: The worker publishes a `/workspace` delta or snapshot reflecting an action only after the store write that holds it succeeded, exactly as PJ-39.
- WST-4: A failed store write fails the action and leaves both the store and `/workspace` unchanged, exactly as PJ-40.
- WST-5: After a `latticed` restart the worker loads the store and serves `/workspace` by snapshot under a fresh incarnation, exactly as PJ-41.
- WST-6: A store file that fails to parse or fails the whole-tree validation of [14-workspace.md](14-workspace.md) stops `latticed` at start, exactly as PJ-42.
- WST-7: An absent store file is an empty workspace, exactly as PJ-43.
- WST-8: `latticed` reads at most `WSPC_STORE_MAX_BYTES` of the store file, and a larger file stops it at start like WST-6.
- WST-9: Every workspace action that changes the tree writes the store inside the serialized arbitration step of WSR-14 of [14-workspace-rpc.md](14-workspace-rpc.md).
- WST-10: The worker never allocates a session, tab, or placement id already present in the loaded store tree, so the uniqueness of WSPC-22 extends across restarts.

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `WSPC_STORE_FILE` | filename of the workspace store in the worker data dir | code const |
| `WSPC_STORE_MAX_BYTES` | max bytes of the store file; holds one workspace tree at the bounds of [14-workspace.md](14-workspace.md) | code const |
