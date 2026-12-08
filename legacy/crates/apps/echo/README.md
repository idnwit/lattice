# lattice-app-echo

Built-in `echo` app: lines sent by viewers, kept in state.

## Responsibilities

The second built-in app after `terminal` (D40). It proves the platform is not biased to the
terminal: no `[[spawn]]`, no process, no journal output. Every change comes from a reducer.

- `start` and `resumed` do nothing: there is nothing to spawn or re-issue.
- `send` appends a [`Line`] with the next sequence number and returns it. Blank text is refused
  ([`EchoError::Empty`]), text over [`MAX_TEXT_BYTES`] too ([`EchoError::TooLong`]); a refused
  call commits no delta.
- `clear` empties the lines. Sequence numbers keep counting.

Not responsible for:

- Processes or output: `on_output`, `on_exit`, and `on_gap` do nothing.
- Keeping lines across a `latticed` restart (see Invariants).

## Design

Contract: `docs/architecture/06-apps.md`. One crate, two parts. `model` and `api` compile into
both; feature `runner` adds the worker side ([`Echo`], a [`lattice_app::App`]); feature `viewer`
adds the deck side ([`EchoViewer`], view trees). Each builds to a WASM module of the package
(D42), exported through `lattice-app-guest`.

- [`EchoState`], [`Line`]: what decks hold and render.
- [`EchoApi`]: reducers `send` ([`Message`] → `u64` seq) and `clear`;
  [`EchoApiClient`] for viewers and the CLI, [`EchoApiRunner`] for the worker host.
- [`EchoViewer`]: lines, a field (`send`), and `Clear`.
- [`EchoParams`], [`EchoError`], [`APP_ID`], [`LINES_CAP`].

## Usage

```rust
use lattice_app::{Caller, Mode, Ticket, hosted};
use lattice_app_echo::{Echo, EchoApiClient, EchoApiRunner, EchoError, Message};

// Worker host: the runner core of one instance (empty params).
let built = hosted::<EchoApiRunner<Echo>>(&[], Mode::Live);
assert!(built.is_some());

// Viewer or CLI: a typed `send`.
fn say<C: Caller>(caller: C) -> Ticket<u64, EchoError> {
    EchoApiClient::new(caller).send(Message::new("hello"))
}
```

## Invariants

- At most [`LINES_CAP`] lines (feature `runner`). A `send` that finds the list full keeps the
  newest `LINES_CAP / 2 - 1` lines, then pushes.
- The next sequence number moves only when `send` commits, so a refused call leaves no hole.
- Restart: actions are never stored (D26) and the app has no process whose output could be
  replayed. So nothing survives a `latticed` restart: the instance restores from an empty journal
  to an empty [`EchoState`], and sequence numbers start again at 1 (06-apps.md, Design philosophy
  rule 2: state not derivable from process output is lost).
