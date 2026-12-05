#![doc = include_str!("../README.md")]
#![deny(clippy::indexing_slicing, clippy::arithmetic_side_effects)]

mod active;
mod calls;
mod files;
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
pub use files::DeckFiles;
pub use lattice_app::{Replica, ReplicaEvent};
pub use lattice_sync_proto::PAIR_TIMEOUT;
pub use link::{DeckError, DeckHost, WorkerLink};
pub use model::{DeckState, PaneId, PaneIdError, WorkerEntry};
pub use notice::{Notice, NoticeKind, Notices, input_label};
pub use pair::{PairPhase, PairedWorker, pair_worker, parse_connect_info};
pub use reconnect::{
    Backoff, CONNECT_TIMEOUT, InputFate, Link, LinkAction, LinkEvent, LinkPhase, RECONNECT_FIRST,
    RECONNECT_MAX,
};
pub use settings::{DeckSettings, Scope, Setting, SettingsError, Stored, write_setting};
pub use status::Status;
pub use wire::StateUpdate;
pub use workers::{WorkerList, monogram};
