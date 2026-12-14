# Instance recovery

Status: draft
Owns: instance restart behavior across a `latticed` restart in R6: stable instance ids, durable creation facts, and the app-state reset.

Abstract: this child of [11-instance-directory.md](11-instance-directory.md) owns what a worker restart means for app instances. Every instance restarts with its unchanged `iid`, while R6 persists no committed app state, so every instance state stream starts from the app's initial state under a fresh incarnation. Terminal scrollback, process output history, and private runner state are outside the R6 guarantee.

## Durable creation facts

- IDR-1: The worker durably stores the creation facts of every live pane-mode instance: `iid`, application id, package, mode, project binding, and create params.
- IDR-2: A scoped instance needs no durable record, because scope reconciliation regenerates it with the same `iid` per ID-36 of [11-instance-directory.md](11-instance-directory.md).
- IDR-3: The creation-fact store follows the file, atomic-write, write-before-delta, load-failure, absent-file, and size-cap rules of [14-workspace-store.md](14-workspace-store.md), with the constants below replacing `WSPC_STORE_FILE` and `WSPC_STORE_MAX_BYTES`.

| Constant | Meaning | Value |
|---|---|---|
| `IDIR_STORE_FILE` | filename of the instance creation-fact store in the worker data dir | code const |
| `IDIR_STORE_MAX_BYTES` | max bytes of the store file; holds `IDIR_MAX_INSTANCES` records | code const |

- IDR-11: The worker writes the creation-fact record of a pane-mode instance before the `/instances` delta that first makes its record present; a failed store write fails the create and leaves both the store and `/instances` unchanged.
- IDR-12: The worker deletes the creation-fact record of a pane-mode instance before the `/instances` delta that commits phase `closing`, or before the removal delta when no `closing` commit precedes removal; a failed store write fails the action and leaves both the store and `/instances` unchanged, so a restart never restarts a `closing`, closed, finished, or removed pane-mode instance.
- IDR-13: When a creation-fact store write succeeds but its matching `/instances` commit fails, the worker restores the previous store contents before reporting the failure.

## Restart behavior

- IDR-4: After loading its stores the worker starts every stored live pane-mode instance and every reconciled scoped instance, each with its unchanged `iid` and in phase `starting`.
- IDR-5: A pane-mode instance that cannot restart because its package or project is unavailable enters phase `failed`.
- IDR-6: In R6 no committed app state survives the restart, so the runner of a restarted instance produces the initial state of its app spec.
- IDR-7: The IDR-6 reset is never silent corruption, because the state stream restarts under a fresh incarnation per ID-37 of [11-instance-directory.md](11-instance-directory.md) and every replica resynchronizes by snapshot.
- IDR-8: Within one `latticed` lifetime a runner restart still recovers committed state exactly per WH-4 of [15-wasm-runtime-host.md](15-wasm-runtime-host.md).
- IDR-9: R6 promises no survival of terminal scrollback, process output history, or private runner state across a `latticed` restart.
- IDR-10: R6 defines no app-state persistence mechanism for worker-resident apps, because durable app state is a later milestone.

## Open questions

- TBD: after `latticed` restarts while `latticed-proc` keeps processes alive, how does an attached app rebuild state from surviving process output?
