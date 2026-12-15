//! Per-instance daemon-backed process host configuration.

use std::path::PathBuf;

use lattice_proc_ipc::JournalId;
use lattice_wasm_runtime::ProcessError;

use crate::error::ProcHostError;
use crate::iid::journal_from_iid;
use crate::replay::ReplayTable;
use crate::template::{SpawnTemplate, validate_templates};

/// Configuration of one instance's daemon-backed process host.
#[derive(Clone, Debug)]
pub struct ProcHostConfig {
    pub(crate) socket: PathBuf,
    pub(crate) iid_text: String,
    pub(crate) journal: JournalId,
    pub(crate) templates: Vec<SpawnTemplate>,
    pub(crate) cwd: String,
    pub(crate) shell: String,
    pub(crate) recovery: Option<ReplayTable>,
}

impl ProcHostConfig {
    /// Validates the instance id, template list, cwd, and shell.
    ///
    /// # Errors
    ///
    /// [`ProcHostError::Config`] when the iid is not 32 lowercase hex, the
    /// template list is invalid, or cwd/shell are empty or contain NUL.
    pub fn try_new(
        socket: PathBuf,
        iid_text: String,
        templates: Vec<SpawnTemplate>,
        cwd: String,
        shell: String,
        recovery: Option<ReplayTable>,
    ) -> Result<Self, ProcHostError> {
        let journal = journal_from_iid(&iid_text)
            .ok_or(ProcHostError::Config(ProcessError::InvalidTemplate))?;
        validate_templates(&templates).map_err(ProcHostError::Config)?;
        if cwd.is_empty() || cwd.as_bytes().contains(&0) {
            return Err(ProcHostError::Config(ProcessError::InvalidTemplate));
        }
        if shell.is_empty() || shell.as_bytes().contains(&0) {
            return Err(ProcHostError::Config(ProcessError::InvalidTemplate));
        }
        Ok(Self {
            socket,
            iid_text,
            journal,
            templates,
            cwd,
            shell,
            recovery,
        })
    }

    /// The daemon socket path.
    pub(crate) fn socket(&self) -> &std::path::Path {
        &self.socket
    }

    /// The 32-hex instance id text.
    pub(crate) fn iid_text(&self) -> &str {
        &self.iid_text
    }

    /// The journal id derived from the raw iid bytes.
    pub(crate) const fn journal(&self) -> JournalId {
        self.journal
    }

    /// The manifest spawn templates.
    pub(crate) fn templates(&self) -> &[SpawnTemplate] {
        &self.templates
    }

    /// The working directory sent in `Spawn`.
    pub(crate) fn cwd(&self) -> &str {
        &self.cwd
    }

    /// The resolved worker shell.
    pub(crate) fn shell(&self) -> &str {
        &self.shell
    }

    /// The replay table when starting from a surviving journal.
    pub(crate) const fn recovery(&self) -> Option<&ReplayTable> {
        self.recovery.as_ref()
    }
}
