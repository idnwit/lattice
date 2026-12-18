//! Worker project records: the durable store (PJ-37 to PJ-43), the
//! `/projects` stream, and `project.*` RPCs (PJR-1 to PJR-16).

mod actions;
mod create;
mod roots;
mod service;
mod store;

pub use create::{FolderCheck, FolderProbe, canonical_dir};
pub use roots::ProjectRoots;
pub(crate) use service::Projects;
pub use store::{PRJ_STORE_FILE, PRJ_STORE_MAX_BYTES, ProjectStore, ProjectStoreError};
