#![doc = include_str!("../README.md")]

mod allowlist;
mod apps;
mod decks_file;
mod delta_queue;
mod error;
mod host;
mod pairing;
mod policy;
mod proc_client;
mod runner;
mod session;
mod spawn;
mod streams;
#[cfg(test)]
mod test_app;
mod ui_tree;
mod wire;

pub use apps::{AppsEffect, AppsRunner, Installed, PackageLoader, RunnerFactory, StateSync};
pub use delta_queue::BootEpoch;

pub use allowlist::Allowlist;
pub use decks_file::DecksFile;
pub use error::WorkerError;
pub use host::WorkerHost;
pub use pairing::{ConnSlot, MAX_PAIRING_CONNS, PairDeny, Pairing, SaveFn, serve_pairing};
pub use policy::{ALLOWLIST_POLL, AllowlistFollower, PeerPolicy, UNKNOWN_REREAD};
pub use proc_client::ProcClient;
pub use runner::{DynRunner, Input, Mode, Step, hosted};
pub use session::{PeerSession, SessionEffect};
pub use streams::WorkerStream;
pub use ui_tree::{
    Action, Created, Layout, MAX_LAYOUT_DEPTH, Node, Session, SessionId, SplitDir, StoreError, Tab,
    TabId, UI_TREE_FILE, UiError, UiFileError, UiStore, UiTree, Workspace, WorkspaceId,
};
