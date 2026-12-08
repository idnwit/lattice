# lattice-app-terminal

Built-in `terminal` app: a shell on a PTY.

## Responsibilities

- `start` spawns the `shell` template from `app.toml` (`$SHELL -l`).
- `input` writes keystrokes straight to the shell. They are never stored.
- Output feeds a VT emulator (private runner memory) and updates [`TermState`].
- `clear` (`ESC[2J` + `ESC[3J`) outside the alternate screen is a clean point: trim.
- The shell exiting ends the instance (`finish`); the pane closes.

Not responsible for:

- Spawning or owning the PTY: the worker host runs the `Spawn`, `Write`, and `Resize` effects.
- Drawing pixels: the viewer emits view trees; decks map colors to tokens.

## Design

Contract: `docs/architecture/06-apps.md`; clean points in › Clean points. One crate, two parts.
`model` and `api` compile into both; feature `runner` adds the worker side ([`Terminal`], a
[`lattice_app::App`]); feature `viewer` adds the deck side ([`TermViewer`], view trees). Each
builds to a WASM module of the package (D42), exported through `lattice-app-guest`.

- [`TermState`]: screen, scrollback, cursor, size, title. Decks hold a replica.
- [`Row`], [`Run`], [`Color`], [`Attrs`], [`Cursor`], [`Size`]: styled rows and geometry.
- [`TerminalApi`]: reducers `input` ([`Input`]) and `resize` ([`Resize`] → [`Size`]);
  [`TerminalApiClient`] for viewers, [`TerminalApiRunner`] for the worker host.
- [`TermViewer`]: the screen as one terminal widget; [`key_bytes`]: keys as xterm bytes.
- [`TermParams`], [`TermError`], [`APP_ID`], [`SCROLLBACK_CAP`].

TBD: the emulator (`vt100`) lives in adapter `lattice-vt`, and apps may not reach adapters
(`.rules/architecture.md`). Inject it through a trait, or move the VT parser into a core crate?

## Usage

```rust
use lattice_app::{Caller, Ticket};
use lattice_app_terminal::{Resize, Size, TermError, TermParams, TerminalApiClient};

// Params of `create`: a shell in `/tmp` at 120 by 40.
let params = TermParams::new("/tmp".to_owned()).with_size(120, 40);
assert_ne!(params, TermParams::new("/tmp".to_owned())); // 80 by 24 by default

// Viewer: resize the pane; the ticket settles with the size now in effect.
fn fit<C: Caller>(caller: C) -> Ticket<Size, TermError> {
    TerminalApiClient::new(caller).resize(Resize::new(120, 40))
}
```

## Errors

- [`TermError::NoShell`]: `input` before the shell bound, or after it exited.
- [`TermError::BadSize`]: a `resize` with a zero side.

## Invariants

- The first process seen in `on_output` or `on_exit` is the shell; output of any other is ignored.
- `scrollback` holds at most [`SCROLLBACK_CAP`] rows; on overflow it keeps the newest half.
- After restore and right after `start`, a live shell gets a PTY resize so full-screen programs
  redraw.
