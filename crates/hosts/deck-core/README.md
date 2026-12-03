# lattice-deck-core

The deck host: everything a deck does except drawing.

## Responsibilities

- Dials workers, subscribes to streams, and sends `create`/`close`/`kill` and app actions
  ([`DeckHost`], [`WorkerLink`], [`LinkCaller`]).
- Keeps one [`Replica`] per visible app instance: full state plus deltas.
- Holds the model views render: workers, links, panes, state glyphs ([`DeckState`],
  [`PaneId`], [`Status`]).
- Runs the deck side of pairing with one in-memory invite ([`PendingInvite`],
  [`serve_pairings`]; D53).
- Supervises reconnects, sans-IO ([`Link`], [`Backoff`]), and the per-pane input notice
  ([`Notices`]).
- Reads and writes `<data dir>/deck`: the deck key, paired workers, and the Connectivity keys
  of `deck/settings.toml` ([`DeckFiles`], [`WorkerList`], [`DeckSettings`]).
- Models the Settings › Connectivity Status block: the home registration, `Test relay`
  ([`status_block`]).

macOS and iOS share this crate unchanged. Only the views in `lattice-deck` differ.

Not responsible for:

- Drawing: it never names NSH.
- The transport: it dials through `lattice_transport::Transport` and never names `quinn`.
- WASM viewers: `lattice-deck` runs them on `lattice-wasm`.
- Local store, layout engine: not implemented.

## Design

Owner specs: `docs/architecture/05-deck.md`, `docs/specs/03-sessions.md`,
`docs/specs/02-connectivity.md`.

| Item | Role |
|---|---|
| [`DeckHost`], [`WorkerLink`] | Dial a worker, subscribe, send `create`/`close`/`kill` and app actions. |
| [`LinkCaller`] | A `lattice_app::Caller` over a link, for generated clients (typed calls, tickets). |
| [`Replica`] | One instance state kept current with deltas (re-exported from `lattice_app`). |
| [`StateUpdate`] | A `Snapshot` or `Change` of a worker's `State` stream, read from a [`lattice_sync_proto::Message`]; [`StateUpdate::apply_to`] feeds it to a [`Replica`]. |
| [`DeckState`] | Workers and their links; what views render. |
| [`PaneId`] | `<tab>.<pane>` ids (`1.2`). |
| [`Status`] | State glyph values and busiest-child priority. |
| [`PendingInvite`], [`InvitePhase`] | The deck's one invite and its states. |
| [`PairingServer`], [`serve_pairings`] | The deck side of pairing (`docs/specs/01-pairing.md`, D53). |
| [`Invites`], [`InviteChange`] | Commands to the invite's owner, the serving task. |
| [`Backoff`] | Waits between dials of a lost worker (`docs/specs/02-connectivity.md` › Reconnect). |
| [`Link`], [`LinkPhase`], [`LinkEvent`], [`LinkAction`], [`InputFate`] | The deck's one reconnect supervisor, sans-IO (`docs/architecture/10-netcore.md` › Link (deck)). |
| [`Notices`], [`Notice`], [`input_label`] | Each pane's input notice while the link is stalled or down (`docs/specs/02-connectivity.md`). |
| [`DeckFiles`], [`WorkerList`] | The deck key and the paired workers in `<data dir>/deck`. |
| [`ActiveWorker`] | The worker the deck links to and shows: the latest on start, then the rail's pick. |
| [`DeckSettings`], [`DeckRelay`], [`Stored`], [`add_pin`], [`remove_pin`] | Connectivity keys of `deck/settings.toml` and relay id pins (`docs/specs/10-settings.md`, rules 29–31a; D54). |
| [`write_setting`], [`Setting`], [`Scope`] | The editor's write of `relay` and `direct` to one scope (`docs/specs/10-settings.md`, rule 29c). |
| [`status_block`], [`HomeTracker`], [`RelayTest`], [`StatusBlock`] | The Settings › Connectivity Status block, sans-IO (`docs/specs/02-connectivity.md`, rules 25–28). |

## Usage

```rust,no_run
# async fn run<T: lattice_transport::Transport>(t: T, worker: lattice_key::NodeId) -> Result<(), lattice_deck_core::DeckError> {
use lattice_deck_core::DeckHost;

let host = DeckHost::new(t);
let mut link = host.open_link(worker).await?;
link.subscribe("inst/1/state".parse().unwrap()).await?;
# Ok(()) }
```

## Errors

- [`DeckError`]: `Transport`, `Remote` (`deck.remote`), `Protocol` ([`DeckError::code`]).
- [`SettingsError`]: `settings.parse`, `settings.invalid` (also a key held in a form the
  editor write cannot change).
- [`PairDeny`]: why a `PairRequest` was refused; a log code only, the worker sees a close.
- [`PairingGone`]: every [`Invites`] handle gets it once the serving task returns or drops.

## Invariants

- One invite at a time; the first valid `PairRequest` wins its secret
  (`docs/specs/01-pairing.md`, Invariant 3).
- [`serve_pairings`] serves at most [`MAX_PAIRING_CONNS`] connections at once and only while
  the invite is `Waiting`; others close as refused.
