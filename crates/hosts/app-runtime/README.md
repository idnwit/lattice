# lattice-app-runtime

Worker app runtime: the composition that turns provisioned packages into
running instances. It owns one `lattice-package-service::PackageService`
over the worker package cache, one `lattice-app-service::AppService` over
the worker `AppHost`, and the `WasmEngine` that compiles runners. Packages
a deck offers through `pkg.inventory` reach the cache through `pkg.get`;
every change of the available set reconciles the host (PP-12 through PP-15,
IM-15 through IM-17).

It owns no socket, task, thread, or clock: the caller runs the driver
futures it returns and passes `now` into `pump`, as both services expect.

## Interface

- `WorkerRuntime::new(cache, engine)` builds the runtime over an opened
  `PackageCache`. Nothing runs before a deck offers its inventory.
  `with_entropy(cache, engine, entropy)` injects the random source of
  reconcile incarnations (SP-73).
- `register_schema(app_id, StateSchema)` names an app's state schema; an
  app without one serves schema version 1 with no validator (ID-27,
  SP-118).
- `set_projects(set)` replaces the worker project set used by pane
  creation and project-mode reconciliation. R5 has no project records, so
  callers seed a fixture project (ROADMAP R5).
- `register(router, deck)` installs `pkg.inventory`, `pkg.get`, the `app`
  intent prefix, `instance.create`, and `instance.close` for calls from
  `deck`. `accept_sync(channel)` returns the sync channel driver.
- `pump(now)` answers `pkg` calls and applies fetch results, reconciles when
  the available set changed, then answers intents, instance calls, and sync
  traffic. Its `RuntimePump::packages.fetch` is the next `pkg.get` to run
  through `fetch_task(conn, fetch)`.
- `last_placement_closed(iid)` closes a pane-mode instance whose last
  placement closed (IM-12): record and state stream retire, the package
  stays (PP-21). Scoped instances are untouched (IM-22). R5 has no
  worker-side `/workspace`, so the owner calls it; R6 drives it from
  `workspace.placement.detach` (WSPC-14).
- `ready().await` is the cancel-safe wakeup for traffic, local host
  mutation, and a deferred reconcile retry; it needs a tokio timer for the
  fetch deadline (PKR-17) and the retry.

## Reconciliation

```mermaid
flowchart LR
    offer["pkg.inventory"] --> desired["desired inventory"]
    fetch["pkg.get + verified install"] --> cache["worker cache"]
    desired --> available["available = desired and cached"]
    cache --> available
    available --> wiring["wiring: decode, compile runner"]
    wiring --> reconcile["AppHost::reconcile"]
```

| Package | Wiring | Rule |
|---|---|---|
| Desired and cached, runner compiles | Desired package with its schema | PP-10, IM-17 |
| Runner refused by the engine, such as an ungranted import | Desired package whose every instantiation fails with the compile error, so its instances end `failed` | WR-19, WA-2 |
| Unreadable or failing verification | Left out: unavailable | PP-10, PP-57 |
| Runner-less (`runner = "none"`) | Left out: the runner host cannot run it | IR open question |

- Each package is decoded and compiled once while it stays available.
- Selection among the wired packages is PP-17 through PP-19; the selected
  set is what `pkg.get` also serves (PP-50).
- Each scoped start or replace draws a fresh state-stream incarnation from
  the random source (SP-73, ID-37). When the source fails, the reconcile
  is deferred and `ready` wakes for its retry, the delay doubling from
  10 ms to 1 s.

## Usage

```rust,no_run
use lattice_app_runtime::WorkerRuntime;
use lattice_link_contract::NodeId;
use lattice_package_cache::{MemoryStore, PackageCache};
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::{MethodRouter, RpcConn};
use lattice_wasm_engine::{EngineLimits, WasmEngine};

fn start<C: ReliableConn>(
    deck: NodeId,
    router: &mut MethodRouter<C::Send>,
) -> Result<WorkerRuntime<MemoryStore>, Box<dyn std::error::Error>>
where
    C::Send: 'static,
{
    let (cache, _discarded) = PackageCache::open(MemoryStore::new())?;
    let runtime = WorkerRuntime::new(cache, WasmEngine::new(EngineLimits::default())?)?;
    runtime.register(router, deck);
    // Owner loop: `runtime.ready().await`, then `runtime.pump(now)?`; run
    // `runtime.fetch_task(conn_to_deck, fetch)` for each returned fetch and
    // `driver.serve()` for each accepted sync channel.
    Ok(runtime)
}
```

## Tests

`tests/` runs a real `lattice-deck-session` deck against the runtime over a
`lattice-reliable-memory` pair, with the committed demo and the test-only
sample package: pane lifecycle, crash isolation, the fail-closed grant
path, and provisioning through the runtime.
