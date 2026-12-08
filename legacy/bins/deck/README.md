# lattice-deck

The deck: the native control center UI, built with NSH in pure-Rust mode.

## Responsibilities

- The M1 PoC shell (D40) over `lattice-deck-ui`: tabs, splits, the `+` menu and the app picker
  of the built-in apps, the close confirmation, and a link status line
  (`docs/specs/features/workspaces-sessions.md` › M1 PoC deck).
- One WASM viewer per live pane (D42), drawn by the view-tree interpreter
  (`docs/architecture/05-deck.md` › View-tree protocol).
- Hold the app list (`lattice-builtin-apps`) and serve packages to the worker (D44).
- The deck side of pairing behind the Add worker dialog: a paste field for the connect info
  (D66; `docs/specs/core/01-connectivity.md`).
- The link to the active worker over one deck transport (D54; `docs/specs/core/01-connectivity.md`).
- Reattach: on each link-up, a tab for each worker instance no pane shows
  (`docs/specs/features/workspaces-sessions.md` › Reattach).
- Settings › Connectivity as a tab (`⌘,` or the rail gear): edits stored to
  `deck/settings.toml`, applied live to the transport (`docs/specs/features/settings.md`,
  rules 16–25). The deck has no relay setting and no relay Status block (D66).
- One deck per data dir: the `flock` on `<data dir>/deck` (`docs/specs/core/00-system-model.md` › rule 2).

Not responsible for:

- A CLI. The deck is GUI-only; `lattice pair` runs on the worker (D66).
- App params. It creates with empty params and links no app crate (D46).
- Workspace data types, files and components shared with other hosts: `lattice-deck-core` and
  `lattice-deck-ui` own them.

## Design

Library crate `lattice_deck` plus the `lattice-deck` binary. Public items:

- `DeckApp`: the root NSH component. `nsh.json` names it as `"root"` for the `nsh` CLI's
  runners (iOS, packaging), through the `lattice-deck/native` module.
- `hold_deck_dir`: takes the exclusive lock on `<data dir>/deck`. The caller keeps the lock
  for the life of the process.

Modules:

- `workspace`: tabs, split trees, panes and focus, as data.
- `link`: the link to the active worker; `instances`: the viewers over it, and reattach.
- `queue`: the link task's bounded command queue; what each command does on a full queue
  (`docs/specs/core/01-connectivity.md`, rule 12a).
- `notice`: a pane's input notice; `os`: OS network changes and wakes (macOS).
- `pairing`, `add_worker`: the Add worker dialog and the deck side of pairing.
- `net`: the deck transport (direct only, no relay), live `direct` changes, pairing and link
  dials through `lattice-conn`.
- `connectivity`: the connectivity owner: stores edits and applies them to `net`.
- `settings`: the Settings tab over that owner; `settings::model` maps settings to the page, `settings::text` holds its own strings.
- `rail`, `status`: the worker rail and the link state.
- `data`: the data dir. `interp`: the view-tree interpreter. `root`: the shell.

The layout follows the window width. On a phone-width window the workspace shows the focused
pane only, with a pager (`pane n/m`).

## Usage

Only macOS has a window backend wired in; on other targets the binary does nothing.

```text
cargo run -p lattice-deck
LATTICE_DECK_LAYOUT=mobile cargo run -p lattice-deck
```

| Env var | Effect |
|---|---|
| `LATTICE_DATA_DIR` | Data dir; else `~/Library/Application Support/lattice` (macOS, iOS), `$XDG_DATA_HOME/lattice`, or `~/.local/share/lattice` |
| `LATTICE_DECK_LAYOUT=mobile` | Opens a 390×844 window to show the mobile layout on macOS; default 1440×900 |
| `RUST_LOG` | Log filter for stderr (`tracing_subscriber::EnvFilter`, as in `latticed`); default `warn` |

A host that mounts the deck itself takes the lock first:

```rust,no_run
let _deck_lock = lattice_deck::hold_deck_dir(None)?;
// Mount `lattice_deck::DeckApp` as the NSH app root while `_deck_lock` lives.
# Ok::<(), &'static str>(())
```

TBD: should a second deck focus the first instance (`docs/specs/core/00-system-model.md` › Open questions)?

## Errors

`hold_deck_dir` returns a code; the binary prints it and exits 1:

- `deck.already_running`: another holder has the lock (another process, or a lock this
  process still holds).
- `deck.data_dir`: there is no data dir, or it is unusable (a symlink, another owner, an I/O
  error).
