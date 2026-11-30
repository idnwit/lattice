# lattice-app

The app contract between the platform and one app: the `App` trait, `Ctx` effects, ids, and `worker/apps` records. Sans-IO.

## Responsibilities

An app is one Rust crate built into a runner (worker) and a viewer (deck). This crate holds what
both sides and the hosts agree on: the [`App`] trait a runner implements, the [`Ctx`] that records
its effects, instance ids, the `worker/apps` records, and the [`AppsAction`]s a deck sends.

Not responsible for:

- Running effects or processes. The worker host runs effects; the deck host applies deltas.
- I/O of any kind: no processes, no sockets, no clock.
- Loading WASM modules (`lattice-wasm`) or the guest ABI (`lattice-app-guest`).
- Package bytes and `app.toml` (`lattice-package`).

## Design

Contract: `docs/architecture/06-apps.md`. Reducers are typed interface methods (D36); hooks stay
in the fixed `App` trait (D37). A runner restores only from its journal in `latticed-proc` (D26).

- [`App`]: runner hooks (`start`, `on_output`, `on_exit`, `on_gap`, `resumed`, `wake`).
- [`macro@interface`]: an app's reducers as a typed trait; generates the action enum, the
  runner adapter ([`Dispatch`]) and a typed client over a [`Caller`] (D36).
- [`Dispatch`], [`AppError`]: the runner side of reducers; app errors cross as `{code, detail}`.
- [`Caller`], [`Ticket`], [`RawTicket`], [`Resolver`], [`CallError`]: the caller side.
- [`Ctx`], [`Effect`]: effects a reducer records; run after commit, dropped on replay.
- [`InstanceId`], [`AppId`], [`PackageHash`], [`ProcRef`]: ids.
- [`InstanceRecord`], [`InstancePhase`]: one row of the `worker/apps` state.
- [`AppsAction`]: `create`, `close`, `kill` on `worker/apps`.
- [`Replica`], [`ReplicaEvent`]: a viewer's copy of one instance state, kept current with deltas.
- [`JournalMeta`]: what `latticed` stores at `Open` to rebuild a runner.
- [`hosted`], [`DynRunner`], [`Input`], [`Step`], [`Mode`]: the runner core: one input in,
  one committed delta and its effects out. Natively in tests, inside the guest in WASM.
- [`view`]: the viewer side: [`view::ViewTree`] vocabulary v0, [`view::Viewer`],
  [`view::DynViewer`], [`view::ViewerCore`].

## Usage

```rust
use lattice_app::{App, Caller, Ctx, ExitStatus, Input, Mode, ProcRef, Ticket, hosted, interface};
use lattice_state::Value;
use serde::{Deserialize, Serialize};

struct Counter;

#[derive(Debug, Serialize, Deserialize, thiserror::Error)]
#[serde(rename_all = "snake_case")]
enum CountError {
    #[error("over the cap")]
    OverCap,
}

impl App for Counter {
    const ID: &'static str = "dev.example.counter";
    type State = Value<u32>;
    type Params = ();
    type Error = CountError;
    fn new(_: &()) -> Self { Self }
    fn start(&mut self, _: &mut Ctx, _: &mut Value<u32>) -> Result<(), CountError> { Ok(()) }
    fn on_output(&mut self, _: &mut Ctx, _: &mut Value<u32>, _: ProcRef, _: &[u8]) {}
    fn on_exit(&mut self, _: &mut Ctx, _: &mut Value<u32>, _: ProcRef, _: ExitStatus) {}
    fn on_gap(&mut self, _: &mut Ctx, _: &mut Value<u32>) {}
}

#[interface]
trait CounterApi: App<State = Value<u32>, Params = (), Error = CountError> {
    fn add(&mut self, ctx: &mut Ctx, state: &mut Value<u32>, req: u32) -> Result<u32, CountError>;
}

impl CounterApi for Counter {
    fn add(&mut self, _: &mut Ctx, state: &mut Value<u32>, req: u32) -> Result<u32, CountError> {
        let total = state.get().saturating_add(req);
        if total > 10 { return Err(CountError::OverCap); }
        state.set(total);
        Ok(total)
    }
}

// Worker host: one runner core per instance. Empty params mean `Params::default()`.
let Some((mut runner, first)) = hosted::<CounterApiRunner<Counter>>(&[], Mode::Live) else {
    panic!("empty params decode as ()");
};
assert_eq!(first.error, None); // `start` succeeded
let step = runner.step(Input::Gap, Mode::Live);
assert_eq!(step.delta, None); // `on_gap` changed no state
assert!(step.effects.is_empty());

// Viewer or CLI: a typed call over any `Caller`.
fn add_two<C: Caller>(caller: C) -> Ticket<u32, CountError> {
    CounterApiClient::new(caller).add(2)
}
```

## Invariants

- Reducers that read process output are deterministic: only `on_output`, `on_exit`, and
  `on_gap` replay, and the host drops effects during replay (06-apps.md, Restore).
- A call runs on a draft of the state: `Ok` commits one delta, `Err` rolls back.
- Runners never read a clock; the host passes [`Millis`].
