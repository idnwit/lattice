#![doc = include_str!("../README.md")]

mod daemon;
mod effects;
mod error;
mod execute;
mod hosting;
mod iid;
mod input_proc;
mod input_writer;
mod replay;
mod service;
mod snapshot;
mod snapshot_reader;
mod template;

pub use daemon::DaemonProcessHost;
pub use error::ProcHostError;
pub use hosting::ProcHostConfig;
pub use iid::{iid_from_journal, journal_from_iid};
pub use replay::ReplayTable;
pub use service::{ProcEvent, ProcMessage, ProcService};
pub use snapshot::{
    EntrySnapshot, EntrySnapshotKind, ExitSnapshot, ProcessSnapshot, RecoverySnapshot,
};
pub use snapshot_reader::read_recovery_snapshot;
pub use template::{SpawnTemplate, resolve_worker_shell};

/// Default daemon socket path for `data_dir` per LP-8.
pub fn default_proc_socket(data_dir: &std::path::Path) -> std::path::PathBuf {
    lattice_proc_client::default_socket_path(data_dir)
}
