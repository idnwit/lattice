# lattice-app-service

Worker binding of one `lattice-app-host::AppHost` to the two wire surfaces of
`docs/specs/app_sdk/15-wasm-runtime-host.md`: app intent calls under the
`app` method prefix (PM-7) and the sync channels serving `/instances` and
every `/instances/<iid>/state` stream. It also serves the pane-mode
lifecycle methods `instance.create` and `instance.close` of
`docs/specs/app_sdk/00-instance-rpc.md`.

The service owns the host, one `lattice-sync-channel::OwnerRouter`, and a
bounded intent queue of `(method, payload, oneshot reply)`. It owns no
socket, task, thread, clock, or lock. The caller picks the executor: it
dispatches accepted calls through its `MethodRouter`, runs each returned
sync channel driver, and calls `pump()` from the one owner loop.

## Interface

- `AppService::new(host)` wraps a host; `host_mut()` registers packages,
  reconciles, and starts instances. New pane `iid`s and state-stream
  incarnations come from the OS random source (SP-73);
  `AppService::with_entropy(host, entropy)` injects a deterministic source
  for tests.
- `register(&mut MethodRouter)` installs the `app` unary prefix handler.
  The handler forwards the full method and raw payload and answers with the
  canonical `IntentResult` bytes; a host `None` resets the call (PM-9,
  WH-14). It also installs `instance.create` and `instance.close`.
- `accept_sync(channel)` returns the explicit `OwnerChannel` driver.
- `accept_intents(channel)` returns the driver future of one intent channel
  (`docs/specs/app_sdk/15-wasm-runtime-intent-stream.md`). Route accepted
  channels by `channel_id()`.
- `pump()` is synchronous and nonblocking: it routes sync events, drains
  up to `APP_INTENT_QUEUE_LEN` queued intents into their per-instance FIFOs,
  then runs work round-robin per instance within `APP_INTENT_QUEUE_LEN +
  PROC_HOST_QUEUE_LEN` items. Intents and journal process events share one
  FIFO per instance bounded by `PROC_HOST_QUEUE_LEN` (WH-54); `enqueue_process_event`
  and `can_accept_process_event` expose the bound, and a full queue resets a
  new intent as unserved. Each commit happens inside the host before its
  answer (WH-39), and its delta is routed to the channel queues before the
  answer is released. The answer may still reach the deck first (WH-44).
- `ready().await` is the cancel-safe wakeup for queued intents and sync
  events.

## Instance methods

| Call | Owner action | Rule |
|---|---|---|
| Non-canonical request | Reset in the handler; the owner never sees it | IR-9 |
| `instance.create` | `AppHost::create_pane_instance` with a random `iid` and incarnation; IR-20 refusals map to `InstanceError` | IR-11, IR-20 |
| Random `iid` already taken, or a zero incarnation | Draw again, at most `MAX_IID_DRAWS` (4) times | ID-25 |
| Host failure, entropy failure, draws spent | Reset: no instance exists | RPC-19 |
| `closing` commit fails | Reset; the instance keeps its phase | IR-16, RPC-19 |
| Sync routing fails mid-call | The answer is still released and an accepted close still finishes; the error returns from `pump` afterwards | IR-17 |
| `instance.close` | Commit phase `closing`, answer `ok`, then retire the runner and stream and remove the record; a bound replica channel resets | IR-16, IR-17, SP-104 |
| Close of an absent, invalid, or scoped `iid` | `unknown_instance` or `not_pane_mode` | IR-10, IR-14 |

The project set is the host's reconciled set. The R6 worker runtime
supplies it from the real `/projects` records of
`docs/specs/app_sdk/14-project.md`; unit tests seed one fixture project.

## Owner loop

```rust,no_run
use lattice_app_host::AppHost;
use lattice_app_service::AppService;
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::{Incoming, MethodRouter, RpcConn};

async fn serve<C: ReliableConn>(rpc: RpcConn<C>) -> Result<(), Box<dyn std::error::Error>>
where
    C::Send: 'static,
{
    let mut service = AppService::new(AppHost::new()?);
    let mut router = MethodRouter::new();
    service.register(&mut router);
    loop {
        tokio::select! {
            incoming = rpc.accept() => match incoming? {
                // Dispatch on a task of the caller's executor in real hosts.
                Incoming::Call(call) => drop(router.dispatch(call)),
                // Run `driver.serve()` on a task of the caller's executor.
                Incoming::Channel(channel) => drop(service.accept_sync(channel)?),
            },
            () = service.ready() => {}
        }
        service.pump()?;
    }
}
```

## Bounds

The private `APP_INTENT_QUEUE_LEN` (64) bounds intents and
`INSTANCE_RPC_QUEUE_LEN` (16) bounds instance calls between handlers and
the owner; one pump answers at most that many of each. A full
queue backpressures handlers with `send().await`; nothing is dropped. The
per-instance work FIFO is bounded by `PROC_HOST_QUEUE_LEN` for intents and
process events together; a full queue resets a new one-shot intent without
dispatch (WH-54). One intent channel has at most `INTENT_STREAM_WINDOW` (16)
frames unanswered (WH-114). Channel intents enter a FIFO only below half its
bound and otherwise wait (WH-115, WH-116). Sync queue bounds belong to
`lattice-sync-channel`.
