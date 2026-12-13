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
- [`AppHost`] registers `/instances` at schema version 1, incarnation 1,
  tip 0 with an empty root map. It registers each runner state stream as
  `/instances/<iid>/state` at tip 0 after `init`, exactly one `state` call,
  and canonical schema decoding succeed.
- `start_instance` uses empty v1 params and projects a worker-mode directory
  record with no project and no extension points. Project binding, modes,
  non-empty params, and close are outside this focused slice.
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
