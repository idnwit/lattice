# lattice-deck-bridge

Sans-IO deck-side bridge for one app instance. The bridge owns one
`lattice-sync-replica::Replica` and one logical viewer component instance,
loads only committed replica state into that viewer, applies the VE-29
view-tree gate, reconciles accepted trees against the per-instance baseline,
and translates viewer actions into full app intent methods.

The crate owns no socket, task, clock, randomness, RPC channel, focus model,
or native element tree. Its caller feeds replica inputs in transport order,
performs replica outputs, supplies `RenderEnv` values, decides when rendering
is needed, and sends returned app intents over RPC.

## Interface map

- [`DeckBridge`] is the per-instance synchronous owner. `handle_replica_input`
  and `poll_replica_output` expose the embedded subscription without hiding
  `Reset` or terminal `Failed` host instructions.
- [`ViewerDriver`] and [`ViewerFactory`] are the invocation and instantiation
  ports. `lattice-wasm-engine::CompiledViewer` implements the factory and
  `ViewerInstance` implements the driver; tests can use scripted fakes.
- `refresh_state` loads committed state when `(incarnation, watermark)`
  changes. It does not reload an unchanged position and does not retry a
  failed load of the identical position in a loop (WR-50).
- `render` validates `RenderEnv`, refreshes state, invokes viewer `render`,
  and returns a closed [`RenderOutcome`]. Accepted trees update the baseline;
  incompatible trees clear it and request the host placeholder; malformed
  trees are discarded while the prior baseline is preserved.
- `handle_input` validates and canonically encodes one input event, invokes
  viewer `handle`, preserves action order and raw payloads, and expands each
  final action segment to `app.<app-id>.<iid>.<action>`.
- `recover_viewer` is the explicit host-controlled recreation path. It drops
  the current WASM instance and reloads current committed state without
  clearing the reconciliation baseline. Automatic recovery is deliberately
  narrower: a dead or missing viewer is instantiated only when a new
  committed state position requires `load`, never merely because the same
  input or render is retried. Viewer traps count cumulatively and stop
  recreation at `MAX_VIEWER_TRAPS` (WR-52, WR-56 through WR-58).

## Minimal use

```rust,no_run
use std::sync::Arc;

use lattice_deck_bridge::DeckBridge;
use lattice_sync_replica::{Replica, ReplicaConfig};
use lattice_sync_state::Registry;
use lattice_wasm_engine::{EngineLimits, WasmEngine};
use lattice_workspace::InstanceId;

# fn example(viewer_bytes: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
let iid = InstanceId::new("00000000000000000000000000000000").expect("valid id");
let replica = Replica::new(ReplicaConfig {
    stream: format!("/instances/{iid}/state"),
    schema_version: 1,
    registry: Registry::new(),
})?;
let engine = WasmEngine::new(EngineLimits::default())?;
let compiled = engine.compile_viewer(viewer_bytes)?;
let mut bridge = DeckBridge::new(
    "demo",
    iid,
    replica,
    Arc::new(compiled),
)?;
# Ok(())
# }
```
