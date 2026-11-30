# lattice-wasm

WASM host for app runners and viewers: ABI v0, core wasm plus postcard (D42, D43), on wasmtime.

## Responsibilities

A package holds two core wasm modules built from the app crate: `runner.wasm`
(`lattice_app_guest::export_runner!`) for workers and `viewer.wasm` (`export_viewer!`) for decks.
The guest runs the runner core or holds the viewer's replica itself. This crate only moves
encoded bytes across the module's memory, so a [`WasmRunner`] is a [`DynRunner`] and a
[`WasmViewer`] a [`DynViewer`], like native ones.

Not responsible for:

- Runner or viewer logic: draft, commit, rollback, and replicas run inside the guest.
- Package bytes, hashes, or manifests (`lattice-package`).
- Running effects or deciding instance phases; the host marks a dead runner `failed`.

## Design

Contract: `docs/architecture/06-apps.md` › Runtimes and limits. Guest side: `lattice-app-guest`.

- [`engine`]: the shared wasmtime engine (cranelift, fuel on). [`Engine`] is re-exported.
- [`WasmApp`]: one compiled runner module; [`WasmApp::instantiate`] per instance.
- [`WasmRunner`]: one instance's module, as a [`DynRunner`].
- [`WasmViewerModule`]: one compiled viewer module; [`WasmViewer`] per pane, a [`DynViewer`].
- [`Limits`]: memory and fuel caps. Default: 64 MiB and 1e9 fuel per call.
  TBD: should the manifest set these (06-apps.md, Manifest)?
- [`WasmError`], [`TRAP`].

## Usage

```rust,no_run
# fn run(bytes: &[u8]) -> Result<(), lattice_wasm::WasmError> {
use lattice_app::Mode;
use lattice_wasm::{Limits, WasmApp, engine};

let app = WasmApp::load(&engine()?, bytes, Limits::default())?;
let built = app.instantiate(&[], Mode::Live); // like `lattice_app::hosted`
# Ok(()) }
```

## Invariants

Sandbox (v0): no imports at all (no WASI, no clock, no host calls), linear memory capped at
[`Limits::memory_bytes`], and [`Limits::fuel_per_call`] fuel per call. A trap, running out of fuel,
or a malformed result kills the module: a runner answers [`TRAP`] from then on and
[`DynRunner::is_dead`] is true, so the host marks the instance `failed`; a viewer draws nothing
and [`DynViewer::is_dead`] is true.

## Errors

[`WasmError`] says why a module cannot load. Codes are stable ([`WasmError::code`]):
`wasm.engine`, `wasm.compile`, `wasm.export` (a missing or mistyped ABI v0 export),
`wasm.import` (any import), `wasm.abi` (another ABI version).
