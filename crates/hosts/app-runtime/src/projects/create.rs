//! The `project.create` checks of PJR-9, in table order.

use std::path::Path;

use lattice_workspace::{
    PRJ_MAX_FOLDER_BYTES, PRJ_MAX_NAME_BYTES, ProjectCreateRequest, ProjectError,
};

/// The first failing row of PJR-9 for `request`; row 1, canonical decode,
/// already passed.
///
/// Every request fails: row 6 checks the configured worker roots of FS-10,
/// and where they are set is an open owner question (PJ-31, ROADMAP R6.8),
/// so until it is decided every folder is denied. Row 7 and the store write
/// of PJ-38 and PJ-39 land with the roots.
///
/// Rows 4 and 5 read the filesystem, so the owner runs this where blocking
/// is allowed.
pub(super) fn first_failure(request: &ProjectCreateRequest) -> ProjectError {
    if request.name.len() > PRJ_MAX_NAME_BYTES || request.folder.len() > PRJ_MAX_FOLDER_BYTES {
        return ProjectError::BoundsExceeded;
    }
    let folder = Path::new(&request.folder);
    if !folder.is_absolute() || !folder.is_dir() {
        return ProjectError::InvalidFolder;
    }
    // FS-8: the canonical form resolves symlinks, `.`, and `..`. A folder
    // that vanished since row 4, or whose canonical form is not UTF-8 (an
    // open PJ question), is not a usable folder.
    let canonical = folder
        .canonicalize()
        .ok()
        .and_then(|path| path.into_os_string().into_string().ok());
    match canonical {
        None => ProjectError::InvalidFolder,
        Some(canonical) if canonical.len() > PRJ_MAX_FOLDER_BYTES => ProjectError::BoundsExceeded,
        Some(_) => ProjectError::FolderDenied,
    }
}
