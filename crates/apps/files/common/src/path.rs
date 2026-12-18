use crate::error::FilesError;

const FILES_MAX_PATH_BYTES: usize = 1024;
const FILES_MAX_NAME_BYTES: usize = 255;

pub(crate) fn validate_rel_path(path: &str) -> Result<(), FilesError> {
    if path.len() > FILES_MAX_PATH_BYTES
        || path.starts_with('/')
        || path.ends_with('/')
        || path.bytes().any(|byte| byte == 0)
    {
        return Err(FilesError::InvalidPath);
    }
    if path.is_empty() {
        return Ok(());
    }
    if path
        .split('/')
        .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return Err(FilesError::InvalidPath);
    }
    Ok(())
}

pub(crate) fn validate_entry_name(name: &str) -> Result<(), FilesError> {
    if name.is_empty()
        || name.len() > FILES_MAX_NAME_BYTES
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.bytes().any(|byte| byte == 0)
    {
        return Err(FilesError::InvalidPath);
    }
    Ok(())
}

pub(crate) fn join_rel_path(dir: &str, name: &str) -> Result<String, FilesError> {
    validate_rel_path(dir)?;
    validate_entry_name(name)?;
    let joined = if dir.is_empty() {
        name.to_owned()
    } else {
        format!("{dir}/{name}")
    };
    validate_rel_path(&joined)?;
    Ok(joined)
}

pub(crate) fn is_descendant_or_self(candidate: &str, dir: &str) -> bool {
    if dir.is_empty() {
        return true;
    }
    candidate == dir
        || candidate
            .strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/'))
}
