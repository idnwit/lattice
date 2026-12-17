//! Relative component splitting and symlink target normalization for confined
//! filesystem resolution.

use std::path::{Component, Path};

use lattice_wasm_runtime::{FsError, RelPath};

pub(super) fn path_components(relative: &RelPath) -> Vec<String> {
    if relative.is_root() {
        Vec::new()
    } else {
        relative.as_str().split('/').map(str::to_owned).collect()
    }
}

pub(super) fn normalize_link_target(
    root: &Path,
    base: &[String],
    target: &Path,
) -> Result<Vec<String>, FsError> {
    if target.is_relative() {
        let mut position = base.to_vec();
        apply_components(&mut position, target)?;
        Ok(position)
    } else {
        let root_parts = root_components(root)?;
        let mut absolute = Vec::new();
        apply_components(&mut absolute, target)?;
        if absolute.len() < root_parts.len()
            || !absolute
                .iter()
                .zip(&root_parts)
                .all(|(left, right)| left == right)
        {
            return Err(FsError::Denied);
        }
        Ok(absolute[root_parts.len()..].to_vec())
    }
}

fn apply_components(position: &mut Vec<String>, target: &Path) -> Result<(), FsError> {
    for component in target.components() {
        match component {
            Component::RootDir | Component::CurDir => {}
            Component::Prefix(_) => return Err(FsError::Denied),
            Component::ParentDir => {
                if position.pop().is_none() {
                    return Err(FsError::Denied);
                }
            }
            Component::Normal(name) => {
                position.push(name.to_str().ok_or(FsError::Denied)?.to_owned());
            }
        }
    }
    Ok(())
}

pub(super) fn root_components(root: &Path) -> Result<Vec<String>, FsError> {
    let mut parts = Vec::new();
    for component in root.components() {
        match component {
            Component::RootDir => {}
            Component::CurDir => return Err(FsError::Denied),
            Component::ParentDir | Component::Prefix(_) => return Err(FsError::Denied),
            Component::Normal(name) => {
                parts.push(name.to_str().ok_or(FsError::Denied)?.to_owned());
            }
        }
    }
    Ok(parts)
}
