# lattice-deck

GPUI deck binary ([D67](../../docs/architecture/decisions.md)). It runs the WASM demo app end to end: the real viewer component on the deck, the real runner component on an in-process worker running the R5 worker app runtime, state through sync replicas, and input as RPC intents.

## Wiring

| Module | Role |
|---|---|
| `main` | Arguments, the GPUI application, and the one deck window |
| `host` | `DeckHost`: owns `DeckSession` on the GPUI main thread and feeds `DeckView` |
| `demo_worker` | Temporary in-process worker behind `connect() -> RpcConn<MemoryConn>`, running `lattice-app-runtime` |
| `fixtures` | Temporary `/workspace` snapshot placing the demo instance |

1. `DeckView` input goes to the session through the `InputSink`; the reply carries the next frame.
2. Session driver tasks run on GPUI's background executor.
3. One foreground task waits on `DeckSession::ready` or an input kick, pumps, and pushes changed frames with `DeckView::set_frame`.
4. A second foreground task accepts the worker's calls, dispatching `pkg.get` to the embedded packages, and turns the worker link `offline` when the connection closes.

## Demo on the runtime

1. The deck embeds the demo package and offers it through `pkg.inventory` (PP-12).
2. The worker pulls it through `pkg.get` (PP-45, PP-74) into a memory cache, verified (PP-14).
3. Reconciliation starts the demo as the worker singleton at its ID-36 `iid` (IM-34); nothing calls `register_package` or `start_instance`.
4. The deck selects the demo viewer by the record's canonical package id (PP-46).
5. The demo stops only with the worker (IM-26).

## Temporary parts

- `demo_worker` is the R4 boundary of exit criterion 5: the deck sees only `connect()`. R6 replaces it with a real node connection and a durable worker cache (PP-8).
- The deck ingests a fixture `/workspace`; `/instances` and the instance state are synced for real.
- The deck embeds no test-only package: the R5 sample package reaches tests only.

## Run and capture

```sh
cargo gc run -p lattice-deck --locked
bins/deck/capture.sh .generated/deck-capture
```

The binary needs X11 or Wayland. Building it on Linux needs `libfontconfig1-dev`, `libxkbcommon-dev`, and `libxkbcommon-x11-dev`. `--width` and `--height` select the initial window size.

The capture script runs the ignored `headless_capture` test. It renders the running deck offscreen through the `wgpu` headless renderer and needs a Vulkan driver, not a display. Mesa lavapipe works. The test writes the proof screenshots named in [docs/screenshots/README.md](../../docs/screenshots/README.md).
