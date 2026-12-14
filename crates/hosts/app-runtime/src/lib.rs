#![doc = include_str!("../README.md")]

mod atomic;
mod error;
mod projects;
mod runtime;
mod wiring;
mod workspace;
mod workspace_store;

pub use error::RuntimeError;
pub use projects::{
    FolderCheck, FolderProbe, PRJ_STORE_FILE, PRJ_STORE_MAX_BYTES, ProjectRoots, ProjectStore,
    ProjectStoreError, canonical_dir,
};
pub use runtime::{RuntimePump, WorkerRuntime};
pub use wiring::StateSchema;
pub use workspace_store::{
    WSPC_STORE_FILE, WSPC_STORE_MAX_BYTES, WorkspaceStore, WorkspaceStoreError,
};
