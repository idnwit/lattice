# lattice-app-host

Focused synchronous worker host for runner-owned app instances. The crate
mediates runner initialization, app intent transactions, canonical state
validation, wholesale root commits, and the `/instances` directory projection
of `docs/specs/app_sdk/15-wasm-runtime-host.md`.

The host owns a `lattice-sync-owner::Owner` but no socket, task, clock,
randomness, RPC framer, or deck bridge. Its caller feeds one intent method at
a time and interprets `None` as the one-shot RPC reset outcome.

## Quick start

```rust,no_run
use std::sync::Arc;

use lattice_app_host::{AppHost, AppPackage};
use lattice_sync_state::Registry;
use lattice_wasm_engine::{EngineLimits, WasmEngine};
use lattice_workspace::InstanceId;

fn state_registry() -> Registry {
    Registry::new()
}

# fn example(component_bytes: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
let engine = WasmEngine::new(EngineLimits::default())?;
let compiled = engine.compile_runner(component_bytes)?;
let package = AppPackage {
    app_id: "demo".to_owned(),
    package_id: "demo@1".to_owned(),
    schema_version: 1,
    registry: state_registry,
    runner_factory: Arc::new(compiled),
    process_using: false,
    queries: Vec::new(),
};
let mut host = AppHost::new()?;
host.register_package(package)?;
let iid = InstanceId::new("00000000000000000000000000000000").expect("valid id");
host.start_instance("demo", iid, 1)?;
# Ok(())
# }
```

## Design

- [`AppPackage`] is immutable package wiring: application id, package id,
  instance-state schema version, a registry constructor, and a factory for
  independent runner instances. [`CompiledRunner`](lattice_wasm_engine::CompiledRunner) implements the factory
  port directly; tests can substitute a deterministic scripted factory.
- [`AppHost`] registers `/instances` at schema version 1, tip 0 with an
  empty root map. `AppHost::with_incarnation` takes the incarnation, which
  a restarting worker draws fresh per owner lifetime (SP-73, SP-88);
  `AppHost::new` uses incarnation 1 for hosts whose replicas never outlive
  them, such as tests and an in-process demo. It registers each runner state stream as
  `/instances/<iid>/state` at tip 0 after `init`, exactly one `state` call,
  and canonical schema decoding succeed.
- [`AppHost::reconcile`] is how instances start: it replaces the desired
  inventory and project set, plans through the sans-IO reconciler, and
  applies the planned actions (see Reconciliation).
- `start_instance` remains for host tests that run one runner without
  provisioning. It uses empty v1 params, projects a worker-mode record with
  no project and no extension points, and is never touched by
  reconciliation.
- `handle_intent_method` parses PM-7 methods, resolves exactly one live
  running or degraded instance, rejects over-`MAX_INTENT_BYTES` payloads
  before dispatch, passes only the final action segment to the runner, and
  invokes `state` once after every completed success or app-error `intent`.
- Successful changed state commits exactly one batch containing exactly one
  root `set` op carrying the complete decoded state before
  `IntentResult::Ok` returns (WH-10, WH-39). Byte-identical state commits
  nothing (WH-11). A valid unchanged guest error returns
  `IntentResult::Error`; differing post-error bytes commit nothing and reset
  without a result (WH-13, WH-38).
- Directory changes are likewise committed as one root `set` batch whose
  complete root map is projected from host-owned instance slots and validated
  by `instances_registry_v1`.
- `set_creation_fact_sink` attaches the [`CreationFactSink`] the host calls
  with the complete live pane-mode fact set before every `/instances`
  delta that adds a pane-mode instance or commits its `closing` or removal
  (IDR-1, IDR-3, IDR-11, IDR-12). A failed write fails the action and
  leaves the store and directory unchanged; a failed directory commit
  after a successful write restores the previous facts, with a distinct
  error if that rollback write fails (IDR-13, IDR-18).
- `set_pending_creation_facts` records stored facts still awaiting a
  restore attempt so later fact writes preserve them (IDR-15, IDR-17).
- `restore_pane_instance` restarts one stored pane-mode instance with its
  unchanged `iid` and phase `starting` when its recorded package matches
  and its project exists; an unavailable package or project enters phase
  `failed` with its directory record kept (IDR-4, IDR-5). Failed restored
  panes keep their validated package id so reconciliation and
  last-placement close still see them.
- `retry_pending_closes` retries pending closes whose store write or
  directory commit failed, cancelling a last-placement close when a
  placement still attaches the instance (IDR-20, IDR-23); an explicit
  `finish_close` removal failure is queued with its own reason and is
  retried regardless of placements, and `has_pending_closes` reports
  whether any remain.
- `register_platform_stream` and `commit_platform_stream` let a worker
  platform stream such as `/workspace` share the host's sync owner, so one
  sync channel serves it beside `/instances`. Its writer validates every
  batch; the `/instances` family stays reserved to the host
  (`AppHostError::ReservedStream`).

## Reconciliation

The `reconcile` module is a pure planner of
`docs/specs/app_sdk/00-instance-modes.md` (IM-12 to IM-27). It owns no
runner, stream, clock, or randomness.

| Input | Meaning |
|---|---|
| [`Desired`] | PP-17 selection: one package and mode per application id |
| project set | Worker [`ProjectId`]s; the R6 runtime supplies real `/projects` records, while unit tests seed a fixture project |
| [`Actual`] | Reconciled instances with package, mode, binding, and phase |

- [`plan`] returns stops, then replaces, then starts, each group in `iid`
  order.
- A scoped singleton sits at its ID-36 [`scoped_iid`], so one scope never
  holds two instances.
- A package change yields `Replace`: the same `iid` restarts under a new
  state-stream incarnation and the old one retires (PP-20, ID-35, ID-37).
- A `failed` instance on its selected package stays failed (WR-55).
- Pane instances never start in [`plan`]. [`plan_create`] runs the IR-20
  checks with an `iid` from injected random bits, and
  [`plan_last_placement_closed`] closes on the last placement (IM-12).

```rust
use std::collections::BTreeSet;

use lattice_app_host::{Actual, Desired, HostAction, plan};

let actions: Vec<HostAction> = plan(&Desired::new(), &BTreeSet::new(), &Actual::new());
assert!(actions.is_empty());
```

`AppHost` applies each action. A start or replace draws a nonzero
incarnation from the caller's source (SP-73). A stop commits phase
`closing`, retires the stream, and removes the record (IR-16, ID-5).

An explicit `instance.close` splits that stop in two so the caller can
answer in between: `begin_pane_close` refuses an invalid or absent `iid`
(`CloseRefusal::UnknownInstance`) and a scoped instance
(`CloseRefusal::NotPaneMode`, IR-14), then commits phase `closing`, or
nothing when the instance is already closing (IR-16, IR-18).
`finish_close` commits the record removal, then retires the runner and
the stream incarnation (IR-17, SP-104); a failed removal keeps the
closing slot, stream, and record consistent for a retry. `close_instance`
commits `closing` then removal; if neither commits it rolls the fact
deletion back and returns the commit error (IDR-12, IDR-13).
`last_placement_closed` returns `Result<Option<HostAction>>` and queues a
pending retry on failure.

## Recovery

A guest failure-class transaction (WR-26) increments the instance's
consecutive failure count and discards the component instance (WR-28).
The host then re-instantiates a fresh runner and drives the recovery
transaction of WH-4 from the last committed state: `load`, exactly one
`state`, canonical validation, and byte equality with the committed input
(WH-24, WH-25). A failed intent is never retried; recovery replaces it.
Each failed recovery attempt that is itself a guest failure class charges the
count once, and the loop stops when the count reaches
`MAX_CONSECUTIVE_RUNNER_FAILURES` (WH-26). A successful recovery or valid
transaction resets the count to zero and leaves the live phase unchanged, so
a recovered instance commits no directory change.

The instance enters phase `failed` when the budget is exhausted or when a
host-side engine or contract failure (never charged to the guest) leaves no
live runner. Recovery never invokes `load` without committed state (WH-6).
Init-time failures retry with a fresh component under the same bound before
the instance is marked `failed`.

A start failure after tip-0 registration, such as a failed commit of the
`running` directory record, is a host failure (WH-43): the host drops the
runner without charging the guest, removes the registered instance state
stream so no orphan is served, records the host error, marks the instance
`failed`, and attempts that directory commit. The slot never holds a runner
or committed state before the `running` record commits.

## Process events and query transactions

- `handle_process_event(iid, event)` delivers one journal `ProcessEvent`
  through the runner `process-event` transaction, validates one `state`
  read, commits through an optional `state-delta` batch (WH-51 to WH-53), and
  closes the process-event ordering boundary so recorded process effects run
  after commit (WH-55, WH-61). A committed `process.finish` moves the
  instance to `closing` and queues its daemon close (PR-58).
- `handle_app_call(method, payload)` returns canonical response bytes for
  both intents and manifest-declared `queries`; a query runs in discard mode,
  requires unchanged committed state, commits nothing, and resets on error
  (WH-63 to WH-66, WH-70).
- `set_process_recoveries` installs retained journal snapshots read at
  startup. `run_start_attempts` then drives `init_replay`, filtered retained
  events, one `state` read, tip-0 registration, process commit, and the
  `running` then optional `degraded` directory projections (PR-55 to PR-67,
  WH-58 to WH-60). Replay template mismatches and unmapped records fail the
  start; a failed instance stays visible.
- `process_instance_iids`, `take_pending_finishes`, and
  `mark_process_daemon_lost` are the runtime-facing hooks for subscriptions,
  finish close/wait/drop, and IDR-27 daemon-loss failure.
