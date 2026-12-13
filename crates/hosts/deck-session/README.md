# lattice-deck-session

Deck binding of one worker connection. A `DeckSession` owns the
`lattice-deck-model::DeckModel`, the `/instances` replica, one
`lattice-deck-bridge::DeckBridge` per attached instance with its
`/instances/<iid>/state` replica link, the deck-local viewer table, and one
intent queue per instance.

The session is a synchronous single owner for the UI thread. It performs no
I/O itself: every sync channel driver and every intent call is a `DeckTask`
future the caller runs on the executor of its choice. Bounded queues and
one-shot replies are the only way back.

## Interface

- `DeckSession::new(rpc, id, title, link)` creates the session and the `/instances`
  subscription task.
- `register_viewer(app_id, DeckViewer)` fills the deck-local viewer table
  (interim app-id table, pending PP-46 viewer selection by package id). A `DeckViewer` carries the viewer factory plus the app's state
  schema version and registry constructor, which the instance replica needs.
- `ingest_workspace` and `set_link` feed the model; `frame()` projects it.
  Workspace placements and directory records decide which instances get a
  viewer (`DeckModel::needs_viewer`).
- `input(ShellInput)` routes through the model. Viewer input reaches the
  bridge, and its intents enter the instance queue. Refusals are recorded as
  the instance's not-delivered notice.
- `pump() -> bool` is synchronous and nonblocking: it applies directory
  changes, feeds state frames to bridges, renders moved committed state into
  the model, reports finished calls, and starts the next queued call.
- `take_tasks()` hands over new driver futures; `ready().await` is the
  cancel-safe wakeup.

## Owner loop

```rust,no_run
use std::sync::Arc;

use lattice_deck_bridge::ViewerFactory;
use lattice_deck_model::{LinkState, WorkerId};
use lattice_deck_session::{DeckSession, DeckViewer};
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::RpcConn;
use lattice_sync_state::Registry;

fn registry() -> Registry {
    Registry::new()
}

async fn run<C>(rpc: RpcConn<C>, viewer: Arc<dyn ViewerFactory>) -> Result<(), Box<dyn std::error::Error>>
where
    C: ReliableConn + Clone + Sync + 'static,
{
    let id = WorkerId::new("worker-a").ok_or("worker id")?;
    let mut session = DeckSession::new(rpc, id, "build-01", LinkState::Connecting);
    let factory = viewer;
    session.register_viewer("dev.lattice.demo", DeckViewer { factory, schema_version: 1, registry });
    loop {
        for task in session.take_tasks() {
            drop(task); // Spawn it on the executor of your choice instead.
        }
        session.ready().await;
        if session.pump() {
            let _frame = session.frame();
        }
    }
}
```

## Behavior

| Event | Session action | Rule |
|---|---|---|
| Live instance the model needs a viewer for (placed, or extension-only), app in table | Attach a bridge and open its state link | WH-20, ID-14, PP-46 (interim: by app id) |
| Extension-only instance stops being live or loses its points | Drop bridge, link, and waiting intents | ID-17 |
| State moved or `RenderEnv` changed | Render with the deck-local `RenderEnv` | WR-59, FC-9, FC-10 |
| Instance live, app not in table | Mark the placement unavailable | PP-48 |
| Committed state but no ready viewer: `load` or `render` failed, or the trap budget is spent | Show the unavailable placeholder until an accepted or incompatible tree | WR-49, WR-51, WR-58 |
| Instance leaves `/instances` | Drop bridge, link, and waiting intents | WS-47, WH-50 |
| Viewer emits intents | Queue FIFO, one call in flight | WR-47, WH-46 |
| Queue already holds `DECK_INTENT_QUEUE_LEN` | Refuse with `intent.queue_full` | WH-47, WH-48 |
| `IntentResult::ok` | Nothing shown changes; the delta renders when it arrives | WH-44, WH-45 |
| `IntentResult::error` | Notice `intent.app_error` | FB-24 |
| Reset, transport failure, or malformed answer | Notice `intent.reset` | FB-24 |

Notices carry the intent's action segment as label (FB-25). Nothing is
retried (WH-49).

## Current limitations

- A closed state or directory link is not reopened; resubscription timing is
  deck policy (WH-30, WH-31) and lands with reconnect handling.
- `/workspace` is not subscribed; hosts ingest it themselves.
- TBD: a viewer `handle` trap retires the viewer, so the same rule shows the
  unavailable placeholder, but no fixture test covers it yet. Should a
  `handle` failure also add an input notice (WR-49)?
