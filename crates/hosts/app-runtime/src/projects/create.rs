//! The `project.create` checks of PJR-9, in table order: rows 2 to 5 per
//! call through the caller's folder probe (PJR-12), row 6 in the owner's
//! atomic step (PJR-10).

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

use lattice_workspace::{
    PRJ_MAX_FOLDER_BYTES, PRJ_MAX_NAME_BYTES, ProjectCreateRequest, ProjectError,
};

/// One folder check: the canonical UTF-8 form of an existing directory,
/// or `None` (rows 4 and 5 of PJR-9).
pub type FolderCheck = Pin<Box<dyn Future<Output = Option<String>> + Send>>;

/// The caller's folder probe. It reads the disk off the owner loop, for
/// instance [`canonical_dir`] on a blocking pool, and resolves within
/// `PRJ_FOLDER_CHECK_TIMEOUT`, answering `None` past it (PJR-13).
pub type FolderProbe = Arc<dyn Fn(PathBuf) -> FolderCheck + Send + Sync>;

/// The blocking filesystem check behind a [`FolderProbe`]: the canonical
/// form of FS-8 of an existing directory, or `None` when `folder` is not
/// one or its canonical form is not UTF-8 (an open PJ question).
///
/// It may block for as long as the filesystem does: never call it on an
/// owner loop.
pub fn canonical_dir(folder: &Path) -> Option<String> {
    if !folder.is_dir() {
        return None;
    }
    folder
        .canonicalize()
        .ok()
        .and_then(|path| path.into_os_string().into_string().ok())
}

/// Rows 2 to 5 of PJR-9: the canonical folder, or the first failure. Only
/// this call waits on `probe` (PJR-14).
pub(super) async fn precheck(
    request: &ProjectCreateRequest,
    probe: &FolderProbe,
) -> Result<String, ProjectError> {
    if request.name.len() > PRJ_MAX_NAME_BYTES || request.folder.len() > PRJ_MAX_FOLDER_BYTES {
        return Err(ProjectError::BoundsExceeded);
    }
    let folder = PathBuf::from(&request.folder);
    if !folder.is_absolute() {
        return Err(ProjectError::InvalidFolder);
    }
    let canonical = probe(folder).await.ok_or(ProjectError::InvalidFolder)?;
    if canonical.len() > PRJ_MAX_FOLDER_BYTES {
        return Err(ProjectError::BoundsExceeded);
    }
    Ok(canonical)
}

/// Row 6 of PJR-9 in the owner's atomic step, for a folder that passed
/// rows 2 to 5.
///
/// Where the configured worker roots of FS-10 are set is an open owner
/// question (PJ-31, ROADMAP R6.8), so until it is decided every folder is
/// denied. Row 7 and the store write of PJ-38 and PJ-39 land with the
/// roots.
pub(super) const fn in_step(_canonical: &str) -> ProjectError {
    ProjectError::FolderDenied
}
