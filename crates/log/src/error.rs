//! Initialization failures.

use std::io;

/// Why [`crate::init`] failed.
#[derive(Debug, thiserror::Error)]
pub enum InitError {
    /// The component name is not 1 to 32 characters of `[a-z0-9-]` starting with a letter.
    #[error("invalid log component name")]
    Component,
    /// Creating the log directory, opening the active file, or starting the writer failed,
    /// or the directory path is not a directory.
    #[error("log i/o failed: {0}")]
    Io(#[source] io::Error),
    /// The log directory or active log file is a symbolic link (LG-18).
    #[error("log directory or file is a symbolic link")]
    Symlink,
    /// The log directory or active log file is not owner-only (LG-17).
    #[error("log directory or file permissions are not owner-only")]
    Permissions,
    /// A global `tracing` subscriber is already installed in this process.
    #[error("a global tracing subscriber is already installed")]
    AlreadyInitialized,
}

impl InitError {
    /// Stable failure class.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Component => "log.component",
            Self::Io(_) => "log.io",
            Self::Symlink => "log.symlink",
            Self::Permissions => "log.permissions",
            Self::AlreadyInitialized => "log.already_initialized",
        }
    }
}
