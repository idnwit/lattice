# lattice-app-guest

WASM guest glue for app runners and viewers: ABI v0, core wasm plus postcard (D43).

## Responsibilities

An app crate built for `wasm32-unknown-unknown` with feature `runner` calls [`export_runner!`]
once with its runner adapter. The guest then runs the whole runner core
([`lattice_app::hosted`]): draft, commit, rollback, and effects are decided inside the module.
Built with feature `viewer`, it calls [`export_viewer!`] with its [`lattice_app::view::Viewer`]:
the guest holds the replica and renders view trees.

Not responsible for:

- Loading, sandboxing, or calling modules. The host (`lattice-wasm`) only moves bytes.
- Exporting both sides from one module: both define `lattice_abi` and `lattice_alloc`.

## Design

Contract: `docs/architecture/06-apps.md` › Runtimes and limits. Encodings are postcard (D19).

All pointers and lengths are `u32` offsets into the guest's exported `memory`. A result is one
`u64`: `ptr << 32 | len` of a buffer the guest owns until its next call. The host copies it out
at once.

| Export | Signature | Does |
|---|---|---|
| `lattice_abi` | `() -> u32` | ABI version, [`ABI_VERSION`] |
| `lattice_alloc` | `(len) -> ptr` | A buffer the host fills; the next call takes it |
| `lattice_init` | `(ptr, len, mode) -> u64` | Params in; `Option<Step>` out (`None`: bad params) |
| `lattice_step` | `(ptr, len, mode) -> u64` | An encoded `Input` in; a `Step` out |
| `lattice_snapshot` | `() -> u64` | The encoded state |

`mode` is `0` for replay and `1` for live. A viewer module exports `lattice_abi`,
`lattice_alloc`, and:

| Export | Signature | Does |
|---|---|---|
| `lattice_load` | `(ptr, len) -> u64` | `(version, full state)` in; `ReplicaEvent` out |
| `lattice_apply` | `(ptr, len) -> u64` | `(version, delta)` in; `ReplicaEvent` out |
| `lattice_render` | `() -> u64` | The `ViewTree` |
| `lattice_handle` | `(ptr, len) -> u64` | A `UiEvent` in; the actions (`Vec<Vec<u8>>`) out |

The functions exist on every target so the app crate type-checks them natively; only on `wasm32`
are they exported (`no_mangle`).

TBD: `wake_at` export (the host has no timers yet), imports (none in v0)?

## Usage

```rust
use lattice_app::view::{Actions, UiEvent, ViewTree, Viewer};
use lattice_state::Value;

#[derive(Default)]
struct CountViewer;

impl Viewer for CountViewer {
    type State = Value<u32>;
    fn render(&self, _: &Value<u32>) -> ViewTree { ViewTree::new() }
    fn handle(&mut self, _: &Value<u32>, _: &UiEvent, _: &Actions) {}
}

lattice_app_guest::export_viewer!(CountViewer);
```

A runner exports its interface adapter, as `lattice-app-echo` does:

```rust,ignore
#[cfg(feature = "runner")]
lattice_app_guest::export_runner!(EchoApiRunner<Echo>);
```

## Errors

- An input that does not decode gives a `Step` with error `guest.bad_input`.
- `lattice_step` before a successful `lattice_init` gives [`NO_RUNNER`].
- An update that does not decode is a `Resync`; an event that does not decode sends nothing.
- A panic aborts: the host sees a trap and marks the instance `failed`.

## Safety

The only `unsafe` is `take`: it rebuilds a buffer [`alloc`] leaked (`.rules/engineering.md`, Lints).
