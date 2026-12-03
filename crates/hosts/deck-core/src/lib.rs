#![doc = include_str!("../README.md")]
#![deny(clippy::indexing_slicing, clippy::arithmetic_side_effects)]

mod active;
mod calls;
mod connectivity;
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

pub use active::{ActiveWorker, Selected};
pub use calls::LinkCaller;
pub use connectivity::{
    Bind, HomeReport, HomeTracker, Mark, REGISTER_TIMEOUT, RelayTest, RttLevel, StatusBlock,
    StatusInput, StatusNotice, StatusRow, TestButton, Tone, short_id, status_block,
};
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
pub use settings::{
    DeckRelay, DeckSettings, Scope, Setting, SettingsError, Stored, add_pin, remove_pin,
    write_setting,
};
pub use status::Status;
pub use wire::StateUpdate;
pub use workers::{WorkerList, monogram};
