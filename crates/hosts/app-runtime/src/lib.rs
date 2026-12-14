#![doc = include_str!("../README.md")]

mod error;
mod projects;
mod runtime;
mod wiring;
mod workspace;

pub use error::RuntimeError;
pub use projects::{
    FolderCheck, FolderProbe, PRJ_STORE_FILE, PRJ_STORE_MAX_BYTES, ProjectRoots, ProjectStore,
    ProjectStoreError, canonical_dir,
};
pub use runtime::{RuntimePump, WorkerRuntime};
pub use wiring::StateSchema;
