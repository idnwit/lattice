# Test fixtures

Small WASM component binaries under `bin/` are checked-in test fixtures of
the `lattice-wasm-engine` integration tests. They are data, not product code;
the workspace never builds or runs them outside those tests.

## Layout

- `guests/` — one minimal Rust `cdylib` crate per fixture. `runner` and
  `viewer` implement the exact `lattice:app@1.0.0` worlds from
  `crates/app-sdk/wasm-runtime/wit` and expose input-selected misbehavior
  (traps, loops, memory growth, oversized or invalid outputs) so host tests
  can drive every failure class. The other guests are deliberate contract
  violations (runtime imports, missing required exports, and mistyped
  results, parameters, and records) plus the additive and 1.1.0 capability
  fixtures listed below.
- `guests/additive-viewer` is a conforming `lattice:app@1.1.0` viewer with
  an additive unknown `extra` export, exercising settings, effects, and
  query host imports and exports.
- `guests/additive-viewer-1-0` is a `lattice:app@1.0.0` viewer with the
  same additive unknown `extra` export, proving WA-12/WR-6 unknown-export
  tolerance on the frozen 1.0.0 path.
- `guests/capability-runner` is a conforming `lattice:app@1.1.0` runner
  exercising process host calls, `state-delta`, `process-event`, and
  `query`.
- `guests/shell-trap-runner` is a conforming `lattice:app@1.1.0` runner that
  spawns its shell in `init` and traps on a `trap` intent payload for real
  daemon replay recovery tests.
- `guests/v1-1-wasi-viewer`, `guests/v1-1-unknown-viewer`, and
  `guests/v1-1-mistyped-viewer` are nonconforming 1.1.0 negative fixtures
  for fail-closed WASI/unknown import rejection and wrong required-export
  signature rejection.
- `guests/v1-2-viewer` is a conforming `lattice:app@1.2.0` viewer with
  settings host calls, exercising the 1.2.0 viewer compile path.
- `guests/async-runner` is a conforming `lattice:app@1.3.0` async runner
  built on `lattice-app-guest`; it exercises async `fs`/`net` capabilities,
  futures `AsyncRead`/`AsyncWrite`/`AsyncSeek`, guest `spawn`/`JoinHandle`
  concurrency, cancellation, spawn limits, chunking, and handle rechecks.
- `guests/async-process-runner` is a conforming `lattice:app@1.3.0` async
  runner fixture importing and calling the legacy `process-host` interface.
- `guests/async-recovery-fail-runner` is a `lattice:app@1.3.0` async runner
  fixture whose `load` always errors and whose `loop` intent traps,
  exercising failed recovery and failure-budget exhaustion.
- `guests/v1-3-viewer` is a conforming `lattice:app@1.3.0` viewer fixture
  importing settings, effects, and query hosts and exercising grant
  fail-closed checks, host calls, traps, and memory/fuel/wall limits on the
  1.3.0 package-version viewer compile path (WA-36, WA-46).
- `guests/v1-3-wasi-runner` is a nonconforming 1.3.0 negative fixture
  importing WASI for fail-closed async inspection rejection.
- `guests/fs-runner` is a conforming `lattice:app@1.2.0` runner exercising
  the read-only `fs-host` interface (`read-dir`, `stat`, `read-text`).
- `guests/fs-process-runner` is a conforming `lattice:app@1.2.0` runner
  exercising a process host call and an `fs-host` read in one `query`.
- `guests/fs-viewer-import` is a nonconforming 1.2.0 viewer importing the
  runner-only `fs-host` interface.
- `guests/fs-mistyped-runner` is a nonconforming 1.2.0 runner whose
  `fs-host.read-text` signature is mistyped.
- `componentize/` — tiny encoder tool wrapping `wit-component`'s
  `ComponentEncoder`; it turns a wit-bindgen core module into a component.
- `bin/` — the committed `.component.wasm` artifacts the tests embed.
- `regen.sh` — full regeneration pipeline.

## Regeneration

```sh
rustup target add wasm32-unknown-unknown
./regen.sh
```

The pipeline matches the proven `.generated/wasm-spike` spike: build each
guest with `wit-bindgen = =0.63.0` for `wasm32-unknown-unknown`, then encode
with `wit-component = =0.262.0`. Naive `wasm32-wasip2` output is unsuitable
because it drags in WASI runtime imports, which v1 forbids.

Fixtures are checked in because regenerating them requires the wasm32 target
and a guest toolchain that contract and host tests should not depend on.
The binaries are small (tens of kilobytes) and change only when the WIT
snapshot or the fixture behaviors change, both rare and reviewable events.
