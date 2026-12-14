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
- IDR-18: When the restoring write of IDR-13 itself fails, the worker reports a distinct creation-fact rollback failure and the original action stays failed.
- IDR-19: In v1 every stored creation-fact `params` field is empty per ID-30 and ID-31; a store with non-empty params fails validation.
- IDR-20: A close or reconcile Stop whose store write or `/instances` commit fails leaves the store and instance unchanged and is retried rather than marked applied, and a failed reconcile action defers reconciliation.

## Restart behavior

- IDR-4: After loading its stores the worker starts every stored live pane-mode instance and every reconciled scoped instance, each with its unchanged `iid` and in phase `starting`.
- IDR-5: A pane-mode instance that cannot restart because its package or project is unavailable enters phase `failed`.
- IDR-14: A recorded project is available when the loaded project set holds its id; a recorded package is available when the worker cache holds verified bytes for its id and the package serves the recorded application id in mode `pane`.
- IDR-15: While no package inventory has been received, a recorded package missing from the cache leaves its instance pending with no `/instances` record, regardless of other cache contents.
- IDR-21: Receiving an inventory resolves pending instances: a recorded package the inventory does not desire or a failed or refused fetch makes it unavailable and enters phase `failed` per IDR-5; a desired package whose fetch is queued or in flight stays pending.
- IDR-22: A cache read error makes the recorded package unavailable immediately, even before any package inventory arrives.
- IDR-23: A pending last-placement close is cancelled when a placement attaches to its instance again before the retry (IM-12).
- IDR-16: When a pending instance's recorded package arrives in the cache, the worker starts it with its unchanged `iid` under a fresh state-stream incarnation per IDR-4 and IDR-7.
- IDR-17: When restoration fails before any `/instances` record is committed, such as at the directory bound or a failed directory commit, the creation fact stays stored and pending and the worker retries; a failed initialization after the record committed leaves the instance in phase `failed`.
- IDR-6: In R6 no committed app state survives the restart, so the runner of a restarted instance produces the initial state of its app spec.
- IDR-7: The IDR-6 reset is never silent corruption, because the state stream restarts under a fresh incarnation per ID-37 of [11-instance-directory.md](11-instance-directory.md) and every replica resynchronizes by snapshot.
- IDR-8: Within one `latticed` lifetime a runner restart still recovers committed state exactly per WH-4 of [15-wasm-runtime-host.md](15-wasm-runtime-host.md).
- IDR-9: R6 promises no survival of terminal scrollback, process output history, or private runner state across a `latticed` restart.
- IDR-10: R6 defines no app-state persistence mechanism for worker-resident apps, because durable app state is a later milestone.

## Open questions

- TBD: after `latticed` restarts while `latticed-proc` keeps processes alive, how does an attached app rebuild state from surviving process output?
