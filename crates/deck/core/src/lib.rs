//! The deck host: everything a deck does except drawing.
//!
//! Owner specs: `docs/architecture/05-deck.md`, `docs/specs/03-sessions.md`,
//! `docs/specs/02-connectivity.md`.
//! macOS and iOS share this crate unchanged. Only the views in `lattice-deck`
//! differ. It dials workers through `lattice_transport::Transport` and never
//! names `quinn` or NSH.
//!
//! It holds one [`Replica`] per visible app instance: full state plus deltas.
//!
//! Not here yet (later layers): local store, layout engine, WASM viewers.
//!
//! # Usage
//!
//! ```no_run
//! # async fn run<T: lattice_transport::Transport>(t: T, worker: lattice_key::NodeId) -> Result<(), lattice_deck_core::DeckError> {
//! use lattice_deck_core::DeckHost;
//!
//! let host = DeckHost::new(t);
//! let mut link = host.open_link(worker).await?;
//! link.subscribe("inst/1/state".parse().unwrap()).await?;
//! # Ok(()) }
//! ```
//!
//! # Key items
//!
//! - [`DeckHost`], [`WorkerLink`]: dial a worker, subscribe, send `create`/`close`/`kill` and app actions.
//! - [`LinkCaller`]: a `lattice_app::Caller` over a link, for generated clients (typed calls, tickets).
//! - [`Replica`]: one instance state kept current with deltas (re-exported from `lattice_app`).
//! - [`StateUpdate`]: a `Snapshot` or `Change` of a worker's `State` stream, read from a [`lattice_sync_proto::Message`];
//!   [`StateUpdate::apply_to`] feeds it to a [`Replica`].
//! - [`DeckState`]: workers and their links; what views render.
//! - [`PaneId`]: `<tab>.<pane>` ids (`1.2`).
//! - [`Status`]: state glyph values and busiest-child priority.
//! - [`PendingInvite`], [`InvitePhase`]: the deck's one invite and its states;
//!   [`PairingServer`], [`serve_pairings`]: the deck side of pairing (specs/01-pairing.md, D53);
//!   [`Invites`], [`InviteChange`]: commands to the invite's owner, the serving task.
//! - [`Backoff`]: waits between dials of a lost worker (specs/02-connectivity.md, Reconnect).
//! - [`Link`], [`LinkPhase`], [`LinkEvent`], [`LinkAction`], [`InputFate`]: the deck's one
//!   reconnect supervisor, sans-IO (10-netcore.md › Link).
//! - [`Notices`], [`Notice`], [`input_label`]: each pane's input notice while the link is
//!   stalled or down (specs/02-connectivity.md › Input notice).
//! - [`DeckFiles`], [`WorkerList`]: the deck key and the paired workers in `<data dir>/deck`.
//! - [`DeckSettings`], [`DeckRelay`], [`add_pin`], [`remove_pin`]: the Connectivity keys of
//!   `deck/settings.toml` and the relay id pins (specs/10-settings.md, rules 29–31a; D54).

#![deny(clippy::indexing_slicing, clippy::arithmetic_side_effects)]

mod calls;
mod files;
mod invite;
mod link;
mod model;
mod notice;
mod pair;
mod reconnect;
mod settings;
mod status;
mod wire;
mod workers;

pub use calls::LinkCaller;
pub use files::{DeckFiles, random_secret};
pub use invite::{EXPIRED, InvitePhase, PairDeny, PendingInvite};
pub use lattice_app::{Replica, ReplicaEvent};
pub use lattice_sync_proto::{INVITE_TTL, PAIR_TIMEOUT};
pub use link::{DeckError, DeckHost, WorkerLink};
pub use model::{DeckState, PaneId, PaneIdError, WorkerEntry};
pub use notice::{Notice, NoticeKind, Notices, input_label};
pub use pair::{
    INVITE_COMMANDS, InviteChange, Invites, MAX_PAIRING_CONNS, PairedWorker, PairingGone,
    PairingServer, serve_pairings,
};
pub use reconnect::{
    Backoff, CONNECT_TIMEOUT, InputFate, Link, LinkAction, LinkEvent, LinkPhase, RECONNECT_FIRST,
    RECONNECT_MAX,
};
pub use settings::{DeckRelay, DeckSettings, SettingsError, add_pin, remove_pin};
pub use status::Status;
pub use wire::StateUpdate;
pub use workers::{WorkerList, monogram};
