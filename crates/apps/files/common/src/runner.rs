use crate::error::FilesError;
use crate::path::{is_descendant_or_self, validate_rel_path};
use crate::port::{FsPort, FsPortError};
use crate::state::{
    FILES_MAX_ERROR_BYTES, FILES_MAX_EXPANDED_DIRS, FilesState, decode_files_state,
    normalize_listing,
};

/// Action segment expanding a directory relative path.
pub const METHOD_EXPAND: &str = "expand";
/// Action segment collapsing a directory relative path.
pub const METHOD_COLLAPSE: &str = "collapse";
/// Action segment selecting a relative path.
pub const METHOD_SELECT: &str = "select";
/// Action segment refreshing root and expanded directory listings.
pub const METHOD_REFRESH: &str = "refresh";

/// Pure runner-side state owner for `dev.lattice.files`.
pub struct RunnerLogic {
    state: FilesState,
}

impl RunnerLogic {
    /// Initial empty state before `init`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: FilesState::initial(),
        }
    }

    /// Initializes the project-mode instance and loads the root directory.
    ///
    /// If reading the root folder returns a typed [`FsPortError`], it stores
    /// the error notice in state rather than trapping the runner.
    ///
    /// # Errors
    ///
    /// [`FilesError::NonEmptyInitParams`] when `params` is non-empty, or
    /// [`FilesError::StateTooLarge`] if the encoded state exceeds bounds.
    pub fn init(&mut self, params: &[u8], fs: &dyn FsPort) -> Result<(), FilesError> {
        if !params.is_empty() {
            return Err(FilesError::NonEmptyInitParams);
        }
        let mut next = FilesState::initial();
        read_into(&mut next, "", fs)?;
        commit_if_valid(&mut self.state, next)
    }

    /// Restores committed canonical state bytes.
    ///
    /// # Errors
    ///
    /// [`FilesError::InvalidState`] when bytes violate the schema.
    pub fn load(&mut self, bytes: &[u8]) -> Result<(), FilesError> {
        self.state = decode_files_state(bytes)?;
        Ok(())
    }

    /// Applies one intent atomically without mutating state on validation failure.
    ///
    /// # Errors
    ///
    /// [`FilesError::UnknownMethod`], [`FilesError::InvalidPayload`],
    /// [`FilesError::InvalidPath`], [`FilesError::TooManyExpanded`], or
    /// [`FilesError::StateTooLarge`].
    pub fn intent(
        &mut self,
        method: &str,
        payload: &[u8],
        fs: &dyn FsPort,
    ) -> Result<(), FilesError> {
        let mut next = self.state.clone();
        match method {
            METHOD_EXPAND => apply_expand(&mut next, payload, fs)?,
            METHOD_COLLAPSE => apply_collapse(&mut next, payload)?,
            METHOD_SELECT => apply_select(&mut next, payload)?,
            METHOD_REFRESH => apply_refresh(&mut next, payload, fs)?,
            _ => return Err(FilesError::UnknownMethod),
        }
        commit_if_valid(&mut self.state, next)
    }

    /// Current validated state.
    #[must_use]
    pub const fn state(&self) -> &FilesState {
        &self.state
    }
}

impl Default for RunnerLogic {
    fn default() -> Self {
        Self::new()
    }
}

fn apply_expand(state: &mut FilesState, payload: &[u8], fs: &dyn FsPort) -> Result<(), FilesError> {
    let path = decode_non_empty_rel_path(payload)?;
    let already = state.expanded.iter().any(|item| item == &path);
    if !already && state.expanded.len() >= FILES_MAX_EXPANDED_DIRS {
        return Err(FilesError::TooManyExpanded);
    }
    let succeeded = read_into(state, &path, fs)?;
    if succeeded && !already {
        state.expanded.push(path);
        state.expanded.sort();
    }
    Ok(())
}

fn apply_collapse(state: &mut FilesState, payload: &[u8]) -> Result<(), FilesError> {
    let path = decode_non_empty_rel_path(payload)?;
    state
        .expanded
        .retain(|item| !is_descendant_or_self(item, &path));
    state
        .dirs
        .retain(|dir, _| !is_descendant_or_self(dir, &path));
    state.error.clear();
    Ok(())
}

fn apply_select(state: &mut FilesState, payload: &[u8]) -> Result<(), FilesError> {
    let path = decode_non_empty_rel_path(payload)?;
    state.selected = path;
    Ok(())
}

fn apply_refresh(
    state: &mut FilesState,
    payload: &[u8],
    fs: &dyn FsPort,
) -> Result<(), FilesError> {
    if !payload.is_empty() {
        return Err(FilesError::InvalidPayload);
    }
    read_into(state, "", fs)?;
    let expanded = state.expanded.clone();
    for dir in &expanded {
        if !read_into(state, dir, fs)? {
            break;
        }
    }
    Ok(())
}

fn decode_non_empty_rel_path(payload: &[u8]) -> Result<String, FilesError> {
    let path = std::str::from_utf8(payload).map_err(|_| FilesError::InvalidPayload)?;
    if path.is_empty() {
        return Err(FilesError::InvalidPath);
    }
    validate_rel_path(path)?;
    Ok(path.to_owned())
}

fn read_into(state: &mut FilesState, path: &str, fs: &dyn FsPort) -> Result<bool, FilesError> {
    match fs.read_dir(path) {
        Ok(listing) => {
            let snapshot = normalize_listing(listing)?;
            state.dirs.insert(path.to_owned(), snapshot);
            state.error.clear();
            Ok(true)
        }
        Err(error) => {
            set_error_notice(state, error);
            Ok(false)
        }
    }
}

fn set_error_notice(state: &mut FilesState, error: FsPortError) {
    let text = error.summary();
    let end = text.floor_char_boundary(FILES_MAX_ERROR_BYTES);
    state.error = text[..end].to_owned();
}

fn commit_if_valid(slot: &mut FilesState, next: FilesState) -> Result<(), FilesError> {
    if next.is_valid() {
        *slot = next;
        Ok(())
    } else {
        Err(FilesError::StateTooLarge)
    }
}
