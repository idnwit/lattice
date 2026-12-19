#![doc = include_str!("../README.md")]

mod async_fs_provider;
mod async_net_provider;
mod async_policy;
mod async_timer_provider;
mod atomic;
mod error;
mod fs_host;
mod instance_store;
mod projects;
mod runtime;
mod wiring;
mod workspace;
mod workspace_store;

pub use async_fs_provider::TokioFsProvider;
pub use async_net_provider::{DnsResolver, SystemResolver, TokioNetProvider};
pub use async_policy::{PolicyFsHost, PolicyNetHost};
pub use async_timer_provider::TokioTimerPort;
pub use error::RuntimeError;
pub use fs_host::ProjectFsHost;
pub use instance_store::{
    IDIR_STORE_FILE, IDIR_STORE_MAX_BYTES, InstanceStore, InstanceStoreError,
};
pub use projects::{
    FolderCheck, FolderProbe, PRJ_STORE_FILE, PRJ_STORE_MAX_BYTES, ProjectRoots, ProjectStore,
    ProjectStoreError, canonical_dir,
};
pub use runtime::{RuntimePump, WorkerRuntime};
mod wiring_v1_3;
pub use wiring::StateSchema;
pub use workspace_store::{
    WSPC_STORE_FILE, WSPC_STORE_MAX_BYTES, WorkspaceStore, WorkspaceStoreError,
};
