# lattice-terminal-emulator

Pure, deterministic terminal emulator for the built-in terminal app. It turns
PTY output bytes into canonical `GridScreen` snapshots and patches, keeps a
bounded scrollback ring, and encodes semantic key, paste, and mouse intents.
It answers terminal queries (modes, identity, size, colors) and supports the
disambiguate flag of the kitty keyboard protocol, per
`docs/specs/apps/01-terminal-emulation.md`.

Each row carries the column count at which it auto-wrapped, which follows it
into scrollback. The emulator
exposes it with the alternate-screen state, and holds the latest `OSC 52` write
(at most `MAX_CLIPBOARD_TEXT_BYTES`) with a count of accepted writes, per
`docs/specs/apps/01-terminal-copy.md`.
It owns no process, PTY, I/O, clock, thread, randomness, or synchronized state.

## Quick start

```rust
use std::time::Duration;
use lattice_terminal_emulator::{Emulator, Publication};
use lattice_terminal_grid::{Row, Color, Run, Cursor, CursorShape, Size, Snapshot};

let mut emulator = Emulator::new(20, 3).expect("valid size");
emulator
    .feed(b"\x1b[32mhi\x1b[0m", Duration::ZERO)
    .expect("bytes parse");
let snapshot = emulator.snapshot().expect("valid screen snapshot");
assert_eq!(snapshot.size().cols(), 20);
assert_eq!(snapshot.cursor().col(), 2);
assert_eq!(emulator.title(), "");

match emulator.publication(Duration::ZERO).expect("publication point") {
    Publication::Patch(patch) => {
        let applied = lattice_terminal_grid::apply_patch(
            &lattice_terminal_grid::Snapshot::try_new(
                Size::try_new(20, 3).expect("size"),
                vec![Row::blank(), Row::blank(), Row::blank()],
                Cursor::new(0, 0, true, CursorShape::Default, false),
            )
            .expect("blank snapshot"),
            &patch,
        )
        .expect("patch applies");
        assert_eq!(applied, snapshot);
    }
    other => panic!("expected patch, got {other:?}"),
}
```
