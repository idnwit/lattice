# lattice-app-macros

`#[interface]` for an app's interface trait: the action enum, the runner adapter, and a typed client (D36).

## Responsibilities

Turns `trait XApi: App<..>` into three items, with the visibility of the trait:

- `XApiAction`: one variant per method, in declaration order, encoded with postcard.
- `XApiRunner<T>`: implements `lattice_app::Dispatch` for any `T: XApi`.
- `XApiClient<C>`: one method per reducer over a `lattice_app::Caller`, returning a
  `lattice_app::Ticket<Res, Error>`.

Not responsible for:

- Being used directly. Use it through `lattice-app` (`#[lattice_app::interface]`).
- Running reducers, committing state, or moving bytes. Hosts do that through `Dispatch`.
- Drafts or prediction: Lattice viewers never predict.

## Design

Contract: `docs/architecture/06-apps.md` › Interface. Ported from realtime-workspace rtf-macros
`#[rtf::interface]` (RFC-0005 §4, §7), without drafts.

- `interface` (attribute macro): the only item. Every method is a reducer shaped
  `fn name(&mut self, ctx: &mut Ctx, state: &mut State, req: Req) -> Result<Res, Error>`.
- Generated code names `::lattice_app` and `::lattice_app::__private::serde`, so an app needs no
  direct path to either for the generated types.
- `#[interface(crate = "path")]` names `lattice-app` when it is not `::lattice_app`.

## Usage

A proc-macro crate cannot run its own macro in a doctest. See `lattice-app` for a compiled
example.

```rust,ignore
#[lattice_app::interface]
pub trait TerminalApi: App<State = TermState, Params = TermParams, Error = TermError> {
    fn resize(&mut self, ctx: &mut Ctx, state: &mut TermState, req: Resize) -> Result<Size, TermError>;
}
// Host: TerminalApiRunner<Terminal>. Viewer:
// TerminalApiClient::new(caller).resize(Resize::new(120, 40))
```

## Invariants

- The variant index is the wire tag. Append new methods at the end; never reorder or remove
  one, so old clients keep working.
- `Req` and `Res` are any serde types (`()` too); `Error` is the app's `App::Error`.
- Types may not name `Self`: the client repeats them.
- App errors cross as `lattice_app::AppError` (`{code, detail}`).
