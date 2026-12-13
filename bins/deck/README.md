# lattice-deck

GPUI deck binary ([D67](../../docs/architecture/decisions.md)). It runs the WASM demo app end to end against its paired worker: the real viewer component on the deck, state through sync replicas, and input as RPC intents, over one `lattice-node` connection.

## Wiring

| Module | Role |
|---|---|
| `main` | Arguments, the node, the GPUI application, and the one deck window |
| `startup` | Data dir (PAIR-15), the pinned worker from `config.toml`, and the node uplink |
| `host` | `DeckHost`: owns the worker binding on the GPUI main thread and feeds `DeckView` |
| `uplink` | Dials, binds, and serves each worker connection; follows the worker's core status |
| `link` | Worker link presentation from the connection and `PeerStatus` (RC-20, RC-21, FB-27) |
| `fixtures` | Temporary `/workspace` snapshot placing the demo instance |
| `demo_worker` | Test only: the worker app runtime over an in-process pair or a loopback node |

1. Startup reads the `config.toml` that `lattice pair` wrote, selects the pinned worker, and starts `lattice-node`.
2. The uplink dials the worker through `NodeDialer`. The first connection creates the `DeckSession`; each later one rebuilds it with `DeckSession::rebind` (RC rebuild steps).
3. After a close or an `Unreachable` dial, the uplink dials again at once. The transport owns the re-dial cadence (RL-15), and the dial waits for it (RL-27, RC-19); the deck has no timer of its own (RC-1).
4. The link follows the node's `PeerStatus`: state, path, and measured RTT while a connection is open; `offline` with the reliable error code when none is (RC-20, RC-21).
5. `DeckView` input goes to the session through the `InputSink`; the reply carries the next frame. Session driver tasks run on GPUI's background executor.
6. One foreground task waits on `DeckSession::ready` or an input kick, pumps, and pushes changed frames with `DeckView::set_frame`. The uplink accepts the worker's calls and dispatches `pkg.get` to the embedded packages (PP-74).

## Demo on the runtime

1. The deck embeds the demo package and offers it through `pkg.inventory` (PP-12), again on every new connection.
2. The worker pulls it through `pkg.get` (PP-45, PP-74), verified (PP-14).
3. Reconciliation starts the demo as the worker singleton at its ID-36 `iid` (IM-34).
4. The deck selects the demo viewer by the record's canonical package id (PP-46).

## Temporary parts

- The deck ingests a fixture `/workspace`; `/instances` and the instance state are synced for real.
- `--relay` is required: the node does not read `[relay] addr` (PAIR-36) yet, and `lattice-node` has no relay-less mode (PAIR-39).
- One worker per deck: several pinned workers need `--worker <peer-id>`.
- Pairing happens outside the deck, through `lattice pair`.

## Run and capture

```sh
cargo gc run -p lattice-deck --locked -- --relay 203.0.113.5:9000
bins/deck/capture.sh .generated/deck-capture
```

The binary needs X11 or Wayland and a paired worker serving the app runtime over `lattice-node`. Building it on Linux needs `libfontconfig1-dev`, `libxkbcommon-dev`, and `libxkbcommon-x11-dev`. `--data-dir`, `--bind`, and `--worker` select the node; `--width` and `--height` select the initial window size.

The capture script runs the ignored `headless_capture` test. It renders the deck over the in-process demo worker offscreen through the `wgpu` headless renderer and needs a Vulkan driver, not a display. Mesa lavapipe works. The test writes the proof screenshots named in [docs/screenshots/README.md](../../docs/screenshots/README.md).
