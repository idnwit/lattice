# Instance recovery
Status: draft
Owns: instance restart behavior across a `latticed` restart: stable instance ids, durable creation facts, R6 app-state reset, and R9 process-journal recovery.
Abstract: this child of [11-instance-directory.md](11-instance-directory.md) owns what a worker restart means for app instances. Every instance restarts with its unchanged `iid`. Version 1.0.0 persists no committed app state, so its state stream starts from initial state; R9 process-using instances with a surviving journal instead rebuild runner state from that journal, while non-process instances keep the R6 reset.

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
- IDR-6: In R6 no committed app state survives the restart, so without a surviving process journal the runner of a restarted instance produces the initial state of its app spec.
- IDR-7: The IDR-6 reset is never silent corruption, because the state stream restarts under a fresh incarnation per ID-37 of [11-instance-directory.md](11-instance-directory.md) and every replica resynchronizes by snapshot.
- IDR-8: Within one `latticed` lifetime a non-process runner restart recovers committed state exactly per WH-4 of [15-wasm-runtime-host.md](15-wasm-runtime-host.md), while a process-using runner follows IDR-28.
- IDR-9: R6 promises no survival of terminal scrollback, process output history, or private runner state across a `latticed` restart.
- IDR-10: R6 defines no app-state persistence mechanism for worker-resident apps, because durable app state is a later milestone.

## Terminal state across an upgrade
A restored instance keeps its recorded package id, so after an upgrade its old runner rebuilds it under the new `latticed`.

- IDR-32: A terminal state holds `alternate_screen`, `wrapped_rows`, and `clipboard_seq` together or not at all, and schema version stays `1`.
- IDR-33: A reader gives a state without them the main screen, no wrapped row, and `clipboard_seq` of `0`, while a new runner writes all three.
- IDR-34: Demanding the three fields would fail that restored instance and strand its process, so no reader does.
- IDR-35: A `latticed` older than these fields cannot serve a package that writes them, so workers upgrade before decks.

## R9 process-using recovery
| Event | Process-using instance | Non-process instance |
|---|---|---|
| `latticed` restart, `latticed-proc` alive | Same `iid`, process refs, and epochs; runner rebuilt from journal; fresh stream incarnation snapshot | IDR-4 and IDR-6 reset per IDR-7 |
| `latticed` restart, exact retained journal | All surviving records retained from `start_off = 0` with no Gap; exact replay enters `running` | Not applicable |
| `latticed` restart, dropped prefix or Gap | No R9 checkpoint; valid replay enters `running` then `degraded` per PR-56 and PR-67 | Not applicable |
| Runner crash or trap in live `latticed` | WR-28 re-instantiation plus current-epoch journal recovery; stream incarnation unchanged | WR-28 and WH-4 recovery |
| Unrecoverable `latticed-proc` connection loss | All process-using instances enter phase `failed`; no auto-respawn | Unaffected |
| Worker reboot | Fresh shell with same `iid`, fresh process epoch, initial state, fresh stream incarnation | Normal restart and reset |
| Shell exits | Runner `finish` closes instance and placements; no restart | Not applicable |
| Deck reconnect | Sync snapshot or journal resume; runner and process untouched | Same |

- IDR-24: IDR-6 and IDR-9 apply only when no process journal survives; for a process-using instance with a surviving journal, R9 journal recovery takes precedence.
- IDR-25: A `latticed` restart with a live `latticed-proc` rebuilds the runner with the same `iid`, journal, process references, and epochs, serves exact replay as `running` or trimmed/Gap replay first as `running` then `degraded`, and presents the recovered state by snapshot under a fresh stream incarnation.
- IDR-26: A worker reboot loses processes and journals, then starts a fresh shell with the same `iid` under a fresh process epoch and initial state per IM-27 and IDR-6.
- IDR-27: An unrecoverable `latticed-proc` loss marks every process-using instance `failed`, never auto-respawns a process, and leaves the failed record visible until close, kill, or reconciliation.
- IDR-28: A runner crash inside a live `latticed` re-instantiates the runner, maps surviving process records and replays retained current-epoch journal state per PR-55 through PR-56 and PR-67 of [03-process.md](03-process.md), keeps the sync stream incarnation per PR-38, and never auto-respawns processes.
- IDR-29: Shell exit triggers runner `finish`, which enters `closing`, waits for remaining processes, and removes the instance and every referencing placement per PR-58 of [03-process.md](03-process.md) and WSPC-43 of [14-workspace.md](14-workspace.md).
- IDR-30: A deck reconnect resumes through the sync snapshot or journal per [../core/04-sync-resume.md](../core/04-sync-resume.md) and never restarts the runner or its processes.
- IDR-31: The platform has no process auto-respawn policy; a process exits once and its exit event is final.

## Open questions
- TBD: what durable marker should preserve a failed instance across `latticed` restart before the user acts?
- TBD: what durable marker should carry a close or kill that `latticed-proc` has not received across a `latticed` restart?
- TBD: how should a kill reach children that called `setsid`, which survive it today?
- TBD: how should the user learn that a fact-store write failed after the workspace commit?
