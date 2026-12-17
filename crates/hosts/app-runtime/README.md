# lattice-app-runtime

Worker app runtime: the composition that turns provisioned packages into
running instances. It owns one `lattice-package-service::PackageService`
over the worker package cache, one `lattice-app-service::AppService` over
the worker `AppHost`, the `WasmEngine` that compiles runners, and the
worker `/workspace` owner of `lattice-workspace-owner`. Packages
a deck offers through `pkg.inventory` reach the cache through `pkg.get`;
every change of the available set reconciles the host (PP-12 through PP-15,
IM-15 through IM-17).

It owns no socket, task, thread, or clock: the caller runs the driver
futures it returns and passes `now` into `pump`, as both services expect.

## Interface

- `WorkerRuntime::new(cache, engine)` builds the runtime over an opened
  `PackageCache`. Nothing runs before a deck offers its inventory, and the
  workspace starts empty. Construction fails with `RuntimeError` when the
  host cannot register its streams, the random source fails, or wasmtime
  rejects the async engine configuration.
  `with_entropy(cache, engine, entropy)` injects the random source of the
  `/instances`, `/workspace`, and reconcile incarnations (SP-73): every
  runtime is a fresh owner lifetime, so a restarted worker serves each
  stream under a fresh incarnation (SP-88, LD-14).
- `with_instance_store(store, facts)` attaches the durable creation-fact
  store of `docs/specs/app_sdk/11-instance-recovery.md` and the facts loaded
  from it; every stored live pane-mode instance restarts with its unchanged
  `iid` once the project set is configured (IDR-1, IDR-3, IDR-4, IDR-5,
  IDR-14 to IDR-17).
- `register_schema(app_id, StateSchema)` names an app's state schema; an
  app without one serves schema version 1 with no validator (ID-27,
  SP-118).
- `with_projects(store, probe, roots)` serves a loaded `ProjectStore`:
  `/projects` by snapshot under a fresh incarnation (PJ-41, SP-123) and
  `project.create` confined to the `ProjectRoots` of
  `docs/specs/app_sdk/04-fs-roots.md`; the store's ids become the project
  set, and a created project joins it and starts reconciliation (PJ-33).
  Its denied-object sources (the Lattice data directory and `~/.ssh`) also
  feed the per-instance `ProjectFsHost` of 1.2.0 `fs-read` runners, which
  re-resolves them on every call.
- `set_projects(set)` replaces the worker project set used by pane
  creation, project-mode reconciliation, and workspace validation; tests
  without a store seed a fixture project.
- `register(router, deck)` installs `pkg.inventory`, `pkg.get`, the `app`
  intent prefix, `instance.create`, `instance.close`, and the four
  `workspace.*` methods for calls from `deck`; after `with_projects` it
  also installs `project.create`. `accept_sync(channel)` returns the sync
  channel driver, which serves `/instances`, every instance state stream,
  `/workspace`, and `/projects`.
- `pump(now)` answers `pkg` calls and applies fetch results, reconciles when
  the available set changed, then answers intents, instance calls, and sync
  traffic. Its `RuntimePump::packages.fetch` is the next `pkg.get` to run
  through `fetch_task(conn, fetch)`.
- `ready().await` is the cancel-safe wakeup for traffic, local host
  mutation, and a deferred reconcile retry; it needs a tokio timer for the
  fetch deadline (PKR-17) and the retry.

## Workspace

| Step | Rule |
|---|---|
| Non-canonical request | Reset in the handler; the owner never sees it (WSR-16) |
| Queue | `WORKSPACE_RPC_QUEUE_LEN` (16) calls between handlers and the owner; one pump answers at most that many |
| Validation | `WorkspaceOwner::handle` against the committed `/instances` root and the `set_projects` set (WSPC-33, IR-21) |
| Commit | One batch per applied action on the host's sync owner; a failed commit resets the call (RPC-19) |
| Detach of the last placement | `AppHost::last_placement_closed`: a pane instance closes, its record and state stream retire, its package stays (IM-12, IM-22, PP-21); the detach is the only IM-12 source |
| Answer | Released after the pump routes the commit, even when routing fails (WSR-19) |

`/workspace` registers at the first draw of the random source. With
`WorkerRuntime::with_workspace_store` (or `new_workspace_store`) it is
durable per `docs/specs/app_sdk/14-workspace-store.md`: the constructor
loads the validated store tree (WST-5), every applied action writes
`workspace.bin` atomically inside its serialized step before the delta
publishes, and a failed write resets the call and leaves both the store
and `/workspace` unchanged (WST-3, WST-4, WST-9). The sync journal stays
memory-only (SP-88); `new` and `with_entropy` build the memory-only
workspace tests use.

## Instance recovery

`InstanceStore::load(data_dir)` reads `IDIR_STORE_FILE` (`instances.toml`),
one `[[instances]]` table per live pane-mode instance with `iid`, `app`,
`package`, `mode`, `project`, and `params`. An absent file is empty
(IDR-3, WST-7). It reads at most `IDIR_STORE_MAX_BYTES` and refuses more
than `IDIR_MAX_INSTANCES` records, duplicate ids, invalid ids or modes,
non-pane records, and non-empty v1 params; such a store is an
`InstanceStoreError` and the worker stops (IDR-3, IDR-19, WST-6, WST-8).

The host writes the complete fact set atomically before every `/instances`
delta that adds a pane-mode instance or commits its phase `closing` or
removal (IDR-11, IDR-12); a failed write fails the action and leaves both
the store and the directory unchanged, while a failed directory commit
after a successful write restores the previous store contents, and a
failed rollback reports a distinct error (IDR-13, IDR-18). A failed close
write therefore never deletes the running instance, and a committed close
or removal never leaves a fact that could resurrect.

On `pump`, `restore_panes` resolves the loaded facts against the project
set, package cache, and provisioning state (IDR-14, IDR-15). An available
package and project start the instance in phase `starting` under a fresh
`/instances/<iid>/state` incarnation whose runner produces the app's
initial state (IDR-4, IDR-6, IDR-7). A missing project, a package read
error, an inventory that does not desire the package, or a refused or
failed fetch enters phase `failed` and keeps its record (IDR-5, IDR-15).
Before any inventory arrives, a missing cached package stays pending with
no directory record regardless of other cache contents; a desired package
whose fetch is queued or in flight also stays pending, and starts once it
arrives (IDR-15, IDR-16). A restore failure before any directory record
commits likewise keeps the fact stored and pending, and retries; pending
facts are preserved by later store writes (IDR-17). Scoped instances are
never stored and reconcile as before (IDR-2). Failed reconcile actions
defer instead of marking the inventory reconciled (IDR-20).

A last-placement close whose store write or `/instances` commit fails
resets the workspace call and stays pending on the host; the runtime
retries it on later pumps and cancels it if a placement attaches again
(IDR-20, IDR-23). A failed explicit `finish_close` removal is queued for
the same retry but is never cancelled by an attachment. Reconcile, restore, and close retry deadlines are separate,
so resolving one cannot leave `ready` waking immediately (IDR-17, IDR-20).

## Projects

`ProjectStore::load(data_dir)` reads `PRJ_STORE_FILE` (`projects.toml`),
one `[[projects]]` table per record with `id`, `name`, `folder`, and
`created`. An absent file is an empty map (PJ-43). It reads at most
`PRJ_STORE_MAX_BYTES` (PJ-44). A file that is larger, unreadable, does not
parse, holds a duplicate id, or fails `validate_projects_v1` is a
`ProjectStoreError` and the worker stops (PJ-42).

`project.create` decodes and checks rows 2 to 5 of PJR-9 in the call's
own handler; the folder checks go through the caller's `FolderProbe`,
which reads the disk off the owner loop, for instance `canonical_dir` on a
blocking pool bounded by `PRJ_FOLDER_CHECK_TIMEOUT` (PJR-12 to PJR-14). A
slow folder therefore holds only its own call. Calls that pass queue for
the owner's atomic step (PJR-10), which evaluates rows 6 to 8 in order:
the canonical folder lies within the `ProjectRoots` and outside the FS-28
denied objects, the map holds fewer than `PRJ_MAX_PROJECTS` records, and
the name is byte-exact new (PJ-47). A passing call allocates a random
16-byte id, assigns a `created` ordinal greater than every existing one
(normally max + 1, PJ-45), writes the store atomically in the PAIR-18
way, and only then commits the `/projects` delta (PJ-38, PJ-39); a failed
write or commit resets the call and leaves both the store and the stream
unchanged (PJ-40).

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
- Version 1.1.0 runner packages use manifest-derived `RunnerGrants` per WR-68.
  When `attach_proc_daemon` (or `attach_proc_socket`) connected the worker to
  `latticed-proc`, each wired 1.1.0 runner gets a per-instance
  `DaemonProcessHost` over a local daemon connection; without a daemon it
  keeps `UnavailableProcessHost` fail-closed. Deck production 1.1.0 viewer
  wiring remains a separate slice.
- Version 1.2.0 runners derive `fs-read` grants from manifest
  `[[capabilities]]` declarations and instantiate with a per-instance
  `ProjectFsHost` over the bound project root (or no root, denying every
  call, for worker-mode instances) and the declared resource prefixes.
  Every call rechecks the resolved resource prefix, root, symlink chain,
  dynamic denied objects, and root-swap confinement (FS-6, FS-11, FS-28,
  FS-29, FS-31, FSR-8).
- Version 1.3.0 async runners derive `AsyncRunnerGrants` from manifest
  version, spawn templates, and `fs`/`net` capability resources, compile
  once on the async engine, and instantiate per context with
  `PolicyFsHost<TokioFsProvider>`, `PolicyNetHost<TokioNetProvider>`, and
  the process host port. Each instance owns one dedicated runner thread with
  a current-thread tokio runtime and bounded command/reply channels, so the
  sync app-host driver never blocks on the caller's runtime; process
  transactions, query discard, recovery, and failure counts follow WH-79
  through WH-101.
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

## Process wiring

`attach_proc_daemon(data_dir)` resolves the LP-8 socket, connects with the
`Hello` handshake, reads retained journal snapshots, installs them as
`ProcessRecovery` values on the host, and wires the daemon process host into
future runner instantiations (LD-28). `attach_proc_socket(recovery)` is the
explicit-socket form.

`pump` drains bounded process messages from bounded subscription threads,
delivers each `Entry` or `Gap` to `AppHost::handle_process_event`, starts
asynchronous close/wait/drop workers for committed runner `finish`, prunes
workspace placements after the close completes, and subscribes every live
process-using instance journal from offset 0 (or the snapshot end offset
after replay). Explicit close, kill, detach, and reconcile stop route through
daemon close/wait/drop; on daemon loss pending and active closes finish
locally and still prune placements (IDR-27, PR-29, PR-30). A kill requested
while a graceful close worker is active escalates the same worker's daemon
close mode rather than starting a second worker (PR-31). A subscription
disconnect pings the control connection before marking process instances
`failed` with no auto-respawn (IDR-27, LD-29). `ready()` waits on the same
bounded process message channel beside package, app, workspace, and project
wakeups.

`pump` enqueues process messages already available from the shared
`ProcService` channel before `AppService::pump` collects that pump's
intents; events preserve journal `seq` order and share each instance's
bounded `PROC_HOST_QUEUE_LEN` FIFO with intents (WH-54, PR-54). A full
instance queue pauses reading the shared proc channel, so messages for other
instances queued behind it wait for a later pump after that queue drains.

`tests/process_wiring.rs` runs a real in-process `latticed-proc` daemon and
the committed terminal package: PTY output into committed state, input and
resize, signal delivery, exit finish with placement removal and journal drop,
exact and degraded journal replay across a worker restart, template mismatch
failure, and daemon-loss failure.

`tests/` runs a real `lattice-deck-session` deck against the runtime over a
`lattice-reliable-memory` pair, with the committed demo and the test-only
sample package: pane lifecycle, crash isolation, the fail-closed grant
path, and provisioning through the runtime. `tests/projects.rs` covers
the store, the PJR-9 row order, creation beneath the roots and its
denials, ordinals, write failures, and restart reload;
`tests/workspace_store.rs` covers workspace durability across restarts,
write-before-delta ordering, corrupt and oversized stores, and id
uniqueness; `tests/instance_recovery.rs` covers pane restart with the
same `iid` and reset state, closed and detached instances never
resurrecting, unavailable packages and projects, pending pre-inventory
and cache-error semantics, failed restored pane closes, store persistence
and bounds, and corrupt or oversized stores. Recovery unit tests cover
pre-slot restore failures, the directory bound, and reconcile deferral.


## Async 1.3.0 capability hosts

For the 1.3.0 async runner world, [`PolicyFsHost`] and [`PolicyNetHost`]
implement the engine's permission-checked async host interfaces. They
evaluate declared `fs` and `net` capability resources on every operation
and fail closed with typed errors. [`TokioFsProvider`] implements the raw
confined filesystem provider with atomic writes, etags, symlink and
root-swap confinement, and denied objects. [`TokioNetProvider`] implements
outbound TCP with canonical target matching, DNS resolution pinning, and
loopback and private address refusal for DNS names. Worker wiring compiles
1.3.0 runners with manifest-derived grants and instantiates their providers
and process host per instance; integration tests in `tests/async_runtime.rs`
drive the checked-in `async-runner` fixture through the real
`AsyncWasmEngine`, while `wiring.rs` and `tests/process_wiring.rs` cover
the full app-host and worker runtime 1.3.0 paths.
