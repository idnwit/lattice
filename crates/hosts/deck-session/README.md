# lattice-deck-session

Deck binding of one worker connection. A `DeckSession` owns the
`/instances`, `/workspace`, and `/projects` replicas, one
`lattice-deck-bridge::DeckBridge` per attached instance with its
`/instances/<iid>/state` replica link, the viewer package fetches and
compiles of this connection, and the pending intents of each instance. The host
owns the deck-wide `lattice-deck-model::DeckModel` and `ViewerPackages`;
the session borrows both through every `input`, `pump`, and `rebind` call,
so they survive connections and serve simultaneous workers. The
crate is the whole deck role of the `pkg` methods;
`lattice-package-service` is the worker role.

The session is a synchronous single owner for the UI thread. It performs no
I/O itself: every sync and intent channel driver and every call is a `DeckTask`
future the caller runs on the executor of its choice. Bounded queues and
one-shot replies are the only way back.

## Interface

- `DeckPackages::new(packages)` holds the built-in packages (PP-22). The
  host registers its `pkg.get` handler on the router of calls the worker
  opens (`register`), so the worker's PP-45 pulls succeed (PP-74, PP-75).
- `ViewerPackages::new(compile, timer, embedded)` holds the deck's viewer
  sources, selected by package id (PP-46 of
  `docs/specs/app_sdk/12-package-viewer.md`). `register_schema(app_id,
  AppSchema)` names an app's state schema (ID-29), and
  `register_viewer(package, app_id, DeckViewer)` adds a ready viewer.
  Fetched packages enter its deck cache only after the PP-70 app check and
  within `DECK_MAX_CACHED_PACKAGES` and `DECK_MAX_CACHE_BYTES` (PP-71,
  PP-72). The host injects the `CompileViewer` closure, which receives the
  viewer module, the package `Manifest`, and `built_in_trusted` (true only
  for embedded deck packages) and runs inside a `DeckTask`, never inside
  `pump` (PP-76). The host chooses the 1.0.0 compile path or the 1.1.0 path
  with manifest-derived `ViewerGrants` from that trust and a cached
  `SettingsSnapshot`. The injected `FetchTimer` bounds one fetch (PP-68).
  `set_overrides(app_id, values)` holds the deck-local setting overrides;
  each viewer gets them resolved against its own package's declarations
  (ST-47), and `DeckSession::settings_changed(&viewers)` hands a change to the
  attached viewers without recreating them (ST-48).
- `DeckSession::new(rpc, id, &viewers)` creates the session, the
  `/instances`, `/workspace`, and `/projects` subscription tasks, and the
  `pkg.inventory` offer of the embedded packages only (PP-12, PP-58). The
  constructor reads the embedded package ids out of the deck-wide viewer
  sources and never takes them over. The host upserts the worker's chrome
  metadata into its owned model before construction. The three replicas
  retain their confirmed state across `rebind` and resume from their
  watermarks (RC-8, RC-11). `new_with_manual_workspace` is retained only for
  fixture-driven tests: it subscribes only to `/instances` and takes a
  manually ingested `/workspace`; the production `lattice-deck` host uses
  `DeckSession::new` for every worker. The host keeps the viewer sources
  across sessions, so a later connection — of this worker or of another —
  fetches no cached package again (PP-65).
- `rebind(rpc, &mut model)` rebuilds the binding on the next connection to
  the same worker (`docs/specs/ui/06-reconnect.md`): it drops the old
  connection's unstarted tasks, fetches, and intent channels (RC-10, unanswered intents
  reported as `intent.reset`), offers the embedded packages again, and
  reopens `/instances`, `/workspace`, `/projects`, and every state
  subscription with the retained replicas, so each resumes from its
  watermark (RC-8) and shown content stays until new state is confirmed
  (RC-11).
- `ingest_workspace(&mut model, root)` is the test compatibility feed used
  only with `new_with_manual_workspace`; replicated sessions ingest confirmed
  `/workspace` snapshots themselves. The host feeds link changes straight
  into its owned model (`DeckModel::set_link`) and projects frames from it
  (`DeckModel::shell_frame`). Workspace placements and directory records
  decide which instances get a viewer (`DeckModel::needs_viewer`).
- `input(&mut model, ShellInput)` routes through the model. Viewer input
  reaches the bridge, and its intents are written to the instance's intent channel. Refusals are
  recorded as the instance's not-delivered notice.
- `pump(&mut model, &mut viewers) -> bool` is synchronous and nonblocking:
  it applies directory, workspace, and projects changes, feeds state frames
  to bridges, delivers finished 1.1.0 query results before rendering, renders
  moved committed state into the model, reports finished calls and package
  jobs, retries terminally failed platform replicas within a bounded budget
  (SP-115), reports finished intents, and starts the pending viewer query, fetch,
  and compile. One pending viewer query at a time is sent as
  `app.<app-id>.<iid>.<method>`; its response bytes, or `None` on reset or
  failure, return through the viewer's `query-result` (WH-67, WH-68).
- `take_tasks()` hands over new driver futures; `ready().await` is the
  cancel-safe wakeup.
- `PlatformRpc::new(rpc)` is the typed client of the project, workspace, and
  instance unary methods of `docs/specs/app_sdk/13-platform-methods.md`:
  `project_create`, `project_rename`, `project_remove`, `session_create`,
  `session_rename`, `session_kill`, `tab_create`, `tab_rename`, `tab_close`,
  `placement_attach`, `placement_detach`, `instance_create`, and
  `instance_close` start their canonically encoded call (WSR-1, PJR-1, IR-1)
  and hand back a `CallReceiver` plus a `DeckTask`. Package inventory and transfer keep their specialized call plumbing.
  `DeckSession::start_project_create`, `start_project_rename`,
  `start_project_remove`, `start_session_create`, `start_session_rename`,
  `start_session_kill`, `start_tab_rename`, and `start_tab_close` start the
  corresponding RPC on the session's connection and return that receiver and
  `DeckTask`; the host spawns the task and reports the one outcome to the
  model.
  The receiver resolves exactly once with a `PlatformOutcome`: `Ok` or
  `Rejected` only from a canonically decoding response, `Malformed` for
  undecodable or non-canonical answer bytes, `Transport` for a reset or
  transport failure, and a dropped call task reads as a closed receiver,
  which callers treat as an unknown transport-class outcome. Dropping a task
  is local abandonment, not cancellation: the request may already have been
  applied, and the current RPC transport cannot reset a call after its
  request side finished. A caller therefore keeps platform call tasks until
  completion on a live connection; dropping them is reserved for connection
  teardown. `Ok`/`Rejected` are RPC-level answers only; authoritative effects
  still arrive through confirmed replicas (PJ-32, WSPC-12, IR-17). No outcome
  is optimistic, nothing mutates the model, and nothing retries. The
  creation sequencer below is the first action sequencing on top of them.
- `create_instance(CreateRequest)` starts one R6 create-then-attach
  sequence of AP-7/AP-12 (`docs/specs/ui/08-app-picker.md`), headless: no
  picker model, no rendering. `CreateRequest::new(app, project, target)`
  validates the application id bounds and the ID-25 project encoding;
  `CreateTarget::existing_tab` and `CreateTarget::new_tab` validate their
  ids and title bounds; fields are private with getters. `ExistingTab`
  skips tab creation; `NewTab` creates the instance, then the tab, then
  the placement. Every next request waits for the previous effect in the
  session-owned confirmed replicas — the instance record in `/instances`,
  the tab and the placement in `/workspace` — never for the RPC answer
  alone, and nothing ever mutates the model optimistically. Placement
  confirmation requires the returned placement id in the target tab
  attached to the created instance (`DeckModel::has_placement_for`).
  Returned tab and placement ids must be nonempty and within
  `WSPC_MAX_ID_BYTES`; a non-conforming id fails the sequence as
  `CreateError::Unknown` rather than wedging a confirmation step.
  `fail_create_unknown(CreateId)` fails one active sequence for host loss
  handling, returning `false` for terminal or unknown ids; a sequence
  compensating a typed attachment failure keeps that typed failure at
  `Attach` (AP-11), while other active sequences fail as
  `CreateError::Unknown` at their current stage. `create_state(CreateId)`
  is the deterministic inspection snapshot for the R6 picker surface with
  getters for phase, known instance/tab/placement, and the `CreateFailure`
  with its stable typed error class (AP-9) and stage. `forget_create` drops retained terminal
  entries. At most `MAX_ACTIVE_CREATES` sequences are active, further
  starts are refused as `CreateStartError::Busy` (code
  `deck.create_busy`) rather than queued without bound. At most
  `MAX_TERMINAL_CREATES` terminal entries are retained; when exceeded,
  the oldest terminal entries are pruned first. Active entries are never
  pruned. Sequence ids are deterministic session ordinals.
  Response-loss correlation is an unresolved protocol question (WSR-19
  to WSR-21, recorded as a `TBD` in `docs/specs/ui/08-app-picker.md`), so
  R6 semantics are conservative: a sequence never retries and never
  guesses object ids after `Malformed`, `Transport`, or a closed receiver
  — those fail the sequence as `CreateError::Unknown` at the current
  stage, with an already known instance id preserved in the failure
  state. A rebind fails every active sequence as transport-class;
  sequences never resume or infer across connections. A sequence
  compensating a typed attach rejection keeps that typed failure at
  `Attach` instead, including across rebind.
  AP-11 close-after-attachment-failure is implemented only in its safe
  interpretation, pending owner confirmation of the ambiguous wording: a
  definitive typed `Rejected` attach outcome auto-closes the created
  instance exactly once; `Malformed`/`Transport` attach outcomes never
  auto-close, because the placement may have been applied. While the
  close is in flight (`CreatePhase::CloseInstance`), `create_state`
  already exposes the typed attach failure at `Attach`; a rejected,
  malformed, or transport-failed close outcome leaves that same failure
  unchanged. Whether a rejected `workspace.tab.create` should close the
  already created instance is likewise an open owner question; the
  sequence conservatively keeps the instance and reports the typed
  failure.

## Owner loop

```rust,no_run
use std::sync::Arc;

use lattice_app_package::Package;
use lattice_deck_model::{LinkState, WorkerId};
use lattice_deck_session::{
    AppSchema, CompileViewer, DeckPackages, DeckSession, FetchTimer, ViewerPackages,
};
use lattice_rpc::MethodRouter;
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::RpcConn;
use lattice_sync_state::Registry;

fn registry() -> Registry {
    Registry::new()
}

async fn run<C>(
    rpc: RpcConn<C>,
    router: &mut MethodRouter<C::Send>,
    built_in: Package,
    compile: CompileViewer,
    timer: FetchTimer,
) -> Result<(), Box<dyn std::error::Error>>
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    let embedded = DeckPackages::new([&built_in]);
    embedded.register(router); // Serves the worker's `pkg.get` (PP-74).
    let mut viewers = ViewerPackages::new(compile, timer, embedded);
    viewers.register_schema("dev.lattice.demo", AppSchema { schema_version: 1, registry });
    let id = WorkerId::new("worker-a").ok_or("worker id")?;
    // The host owns the deck-wide model and upserts the worker's chrome
    // metadata before constructing the session.
    let mut model = lattice_deck_model::DeckModel::default();
    model.upsert_worker(lattice_deck_model::WorkerConfig::new(
        id.clone(),
        "build-01",
        LinkState::Connecting,
    ));
    let mut session = DeckSession::new(rpc, id, &viewers);
    loop {
        for task in session.take_tasks() {
            drop(task); // Spawn it on the executor of your choice instead.
        }
        session.ready().await;
        if session.pump(&mut model, &mut viewers) {
            let _frame = model.shell_frame();
        }
    }
}
```

## Behavior

| Event | Session action | Rule |
|---|---|---|
| Live instance the model needs a viewer for (placed, or extension-only), package embedded, cached, or registered | Attach a bridge and open its state link | WH-20, ID-14, PP-46, PP-65 |
| Same, package bytes here but no compiled viewer | Show no content; compile in a `DeckTask`, one at a time, then attach | PP-62, PP-76 |
| Same, package missing | Show no content; fetch it through `pkg.get`, one at a time and once per connection, then attach | PP-49, PP-62, PP-66, PP-67 |
| Fetched package of another app, cache full, or `DECK_MAX_CACHED_PACKAGES` missing packages already tracked | Unavailable placeholder; nothing is cached or fetched | PP-70, PP-72, PP-77 |
| Fetch fails, times out at `PKG_FETCH_DEADLINE`, or the bytes fail PKR-12 | Unavailable placeholder until the next connection; nothing is cached | PP-48, PP-64, PP-68, PP-69 |
| Extension-only instance stops being live or loses its points | Drop bridge, link, and unwritten intents | ID-17 |
| State moved or `RenderEnv` changed | Render with the deck-local `RenderEnv` | WR-59, FC-9, FC-10 |
| Package id malformed, manifest app differs, app schema unknown, or viewer does not compile | Mark the placement unavailable | PP-48, PP-59..61 |
| Committed state but no ready viewer: `load` or `render` failed, or the trap budget is spent | Show the unavailable placeholder until an accepted or incompatible tree | WR-49, WR-51, WR-58 |
| Instance leaves `/instances` | Drop bridge, link, and unwritten intents | WS-47, WH-50 |
| Viewer emits intents | Write each at once on the instance's intent channel, opened at the first one | WR-47, WH-46, WH-104 |
| Unanswered intents would pass `DECK_INTENT_PENDING_LEN` or `DECK_INTENT_PENDING_BYTES` | Refuse with `intent.queue_full` | WH-47, WH-48 |
| Intent channel ends | Report every unanswered intent as `intent.reset`; the next opens a new channel | WH-111..113 |
| `IntentResult::ok` | Nothing shown changes; the delta renders when it arrives | WH-44, WH-45 |
| `IntentResult::error` | Notice `intent.app_error` | FB-24 |
| Reset, transport failure, or malformed answer | Notice `intent.reset` | FB-24 |

Notices carry the intent's action segment as label (FB-25). Nothing is
retried (WH-49).

## Current limitations

- On a live connection a closed platform stream link (`/instances`,
  `/workspace`, or `/projects`) is not reopened merely because it closed. A
  terminally failed platform replica is retried as a fresh SP-115
  subscription with a bounded in-connection budget; a closed state link
  resubscribes per WH-30 and WH-31. `rebind` reopens all of them on the next
  connection and resets the platform recovery budget. Once that budget is
  exhausted the stream serves retained confirmed state until the next rebind.
- A sequence waiting for a confirmed record, tab, or placement has no
  confirmation timeout: it waits until the replica confirms or the
  connection rebinds and fails it transport-class. Whether creation needs
  a bounded wait is an open question in `docs/specs/ui/08-app-picker.md`.
- The deck cache lives in memory inside the host-owned `ViewerPackages`;
  persistence across deck restarts is an open PP question. Cache reuse is
  across the worker connections of one deck, not across decks. The session
  accepts no calls; the host accepts the worker's calls and registers the
  `DeckPackages` handler.
- TBD: a viewer `handle` trap retires the viewer, so the same rule shows the
  unavailable placeholder, but no fixture test covers it yet. Should a
  `handle` failure also add an input notice (WR-49)?
