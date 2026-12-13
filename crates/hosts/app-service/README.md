# lattice-app-service

Worker binding of one `lattice-app-host::AppHost` to the two wire surfaces of
`docs/specs/app_sdk/15-wasm-runtime-host.md`: app intent calls under the
`app` method prefix (PM-7) and the sync channels serving `/instances` and
every `/instances/<iid>/state` stream.

The service owns the host, one `lattice-sync-channel::OwnerRouter`, and a
bounded intent queue of `(method, payload, oneshot reply)`. It owns no
socket, task, thread, clock, or lock. The caller picks the executor: it
dispatches accepted calls through its `MethodRouter`, runs each returned
sync channel driver, and calls `pump()` from the one owner loop.

## Interface

- `AppService::new(host)` wraps a host; `host_mut()` registers packages and
  starts instances.
- `register(&mut MethodRouter)` installs the `app` unary prefix handler.
  The handler forwards the full method and raw payload and answers with the
  canonical `IntentResult` bytes; a host `None` resets the call (PM-9,
  WH-14).
- `accept_sync(channel)` returns the explicit `OwnerChannel` driver.
- `pump()` is synchronous and nonblocking: it routes sync events, then
  answers up to `APP_INTENT_QUEUE_LEN` queued intents. Each commit happens
  inside the host before its answer (WH-39), and its delta is routed to the
  channel queues before the answer is released. The answer may still reach
  the deck first (WH-44).
- `ready().await` is the cancel-safe wakeup for queued intents and sync
  events.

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

The private `APP_INTENT_QUEUE_LEN` (64) bounds intents between handlers and
the owner. A full
queue backpressures handlers with `send().await`; nothing is dropped. Sync
queue bounds belong to `lattice-sync-channel`.
