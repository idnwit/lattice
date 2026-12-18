#![doc = include_str!("../README.md")]

mod error;
mod path;
mod port;
mod runner;
mod state;
mod viewer;

#[cfg(test)]
mod tests;

pub use error::FilesError;
pub use port::{FsDirListing, FsEntry, FsEntryKind, FsPort, FsPortError};
pub use runner::{METHOD_COLLAPSE, METHOD_EXPAND, METHOD_REFRESH, METHOD_SELECT, RunnerLogic};
pub use state::{
    DirSnapshot, FILES_TYPE_NAME, FilesState, SCHEMA_VERSION, decode_files_state,
    encode_files_state, files_registry,
};
#[cfg(test)]
pub(crate) use state::{FILES_MAX_EXPANDED_DIRS, FILES_TREE_DOMAIN, FILES_TREE_VERSION};
#[cfg(test)]
pub(crate) use viewer::{FILES_MAX_VISIBLE_ROWS, KEY_EMPTY, KEY_ERROR, row_key};
pub use viewer::{FilesAction, KEY_HEADER, KEY_REFRESH, KEY_TOOLS, ViewerLogic};
