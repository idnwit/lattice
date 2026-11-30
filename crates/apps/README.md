# apps

Runs apps: the app contract, WASM packages and their host, the built-in apps.

A library composite at L0 tagged `platform` ([BRICKIE.md](../../BRICKIE.md)). The graph lives in [`brickie.toml`](brickie.toml); `brickie design show --in apps` prints it.

## Responsibilities

- The app contract: the `App` trait, `Ctx` effects, instance ids and records, `worker/apps` actions, the view tree.
- The `#[interface]` macro that turns an interface trait into actions, a runner adapter and a typed client (D36).
- Packages: the `app.toml` manifest, package bytes, the blake3 hash and its verification (D44).
- The WASM ABI v0 on both sides: the guest glue and the wasmtime host (D42, D43).
- The built-in apps and their embedding into the deck.

Not responsible for:

- Choosing when an instance runs, restores or closes: the worker host does ([`hosts`](../hosts/README.md)).
- Drawing: viewers emit a view tree; the deck interprets it. App crates never reach NSH (D42).
- Processes and PTYs: `latticed-proc` owns them ([04-worker](../../docs/architecture/04-worker.md)).

## Children

| Child | Crate | Responsibility |
|---|---|---|
| `app` | [`lattice-app`](app/README.md) | App contract: `App`, `Ctx`, instance ids and records, `worker/apps` actions. Sans-IO |
| `app-macros` | [`lattice-app-macros`](app-macros/README.md) | Proc macro `#[interface]`: action enum, runner adapter, typed client (D36) |
| `app-guest` | [`lattice-app-guest`](app-guest/README.md) | WASM guest glue (ABI v0, D43): `export_runner!` and the module exports. Allowed `unsafe` |
| `package` | [`lattice-package`](package/README.md) | Packages (D44): `app.toml` manifest and spawn templates, package bytes, hash and verification |
| `wasm` | [`lattice-wasm`](wasm/README.md) | wasmtime host (ABI v0, D43): runs runner and viewer modules under fuel and memory caps |
| `builtin-apps` | [`lattice-builtin-apps`](builtin-apps/README.md) | Built-in packages (D44): `build.rs` builds the sibling apps to wasm, packs and embeds them |
| `terminal` (group `shipped`) | [`lattice-app-terminal`](terminal/README.md) | Terminal app: vt100 emulator in the runner, synced `TermState`, terminal viewer |
| `echo` (group `shipped`) | [`lattice-app-echo`](echo/README.md) | Echo app: no process; the runner keeps sent lines (D40) |

Every child except `app-guest` is exported; `shipped` is exported as a group, for tests. Inner layers: the `runtime` row (`wasm`, `shipped`) uses the `format` row (`app-guest`, `package`); both use `app`.

## Design

- Each built-in app is one crate with an `app.toml`, built to a runner and a viewer WASM module ([06-apps](../../docs/architecture/06-apps.md) › Distribution).
- The worker ships no app; the deck embeds the packages and serves them to workers (D44).
- Owner docs: [06-apps](../../docs/architecture/06-apps.md); decisions D36, D40, D42–D44.
