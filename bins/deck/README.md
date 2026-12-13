# lattice-deck

GPUI deck binary for R4 ([D67](../../docs/architecture/decisions.md)). It runs the WASM demo app end to end: the real viewer component on the deck, the real runner component on an in-process demo worker, state through sync replicas, and input as RPC intents.

## Wiring

| Module | Role |
|---|---|
| `main` | Arguments, the GPUI application, and the one deck window |
| `host` | `DeckHost`: owns `DeckSession` on the GPUI main thread and feeds `DeckView` |
| `demo_worker` | Temporary demo host behind `connect() -> RpcConn<MemoryConn>` |
| `fixtures` | Temporary `/workspace` snapshot placing the demo instance |

1. `DeckView` input goes to the session through the `InputSink`; the reply carries the next frame.
2. Session driver tasks run on GPUI's background executor.
3. One foreground task waits on `DeckSession::ready` or an input kick, pumps, and pushes changed frames with `DeckView::set_frame`.
4. A second foreground task accepts the worker's calls, dispatching `pkg.get` to the embedded packages, and turns the worker link `offline` when the connection closes.

## Temporary parts

- `demo_worker` is the R4 boundary of exit criterion 5: the deck sees only `connect()`. R6 replaces it with a real node connection.
- The demo instance is a worker singleton with the constant id `DEMO_IID` and incarnation 1. R5 allocates ids (ID-25).
- The deck ingests a fixture `/workspace`; `/instances` and the instance state are synced for real.
- The deck embeds the demo package and selects its viewer by the directory record's package id (PP-46). The demo worker projects that canonical id but serves no `pkg` methods; the deck's `pkg.inventory` offer is reset and ignored until WP9 wires provisioning. The deck answers the worker's `pkg.get` for its embedded package (PP-74).

## Run and capture

```sh
cargo gc run -p lattice-deck --locked
bins/deck/capture.sh .generated/deck-capture
```

The binary needs X11 or Wayland. Building it on Linux needs `libfontconfig1-dev`, `libxkbcommon-dev`, and `libxkbcommon-x11-dev`. `--width` and `--height` select the initial window size.

The capture script runs the ignored `headless_capture` test. It renders the running deck offscreen through the `wgpu` headless renderer and needs a Vulkan driver, not a display. Mesa lavapipe works. The test writes the R4 proof screenshots named in [docs/screenshots/README.md](../../docs/screenshots/README.md).
