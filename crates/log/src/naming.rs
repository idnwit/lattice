//! The file names this crate owns in a log directory.
//!
//! A component owns exactly `<component>.jsonl` (active) and `<component>.<k>.jsonl` for
//! `k` in `1..max_files` (rotated, `1` newest), per `docs/specs/operations/02-logs.md`
//! LG-1 and LG-10. No other name is ever renamed or deleted.

use crate::InitError;
use std::path::{Path, PathBuf};

/// Longest component name.
const MAX_COMPONENT_LEN: usize = 32;

/// A validated component name: 1 to 32 characters of `[a-z0-9-]`, starting with a letter,
/// so a file name built from it never leaves the log directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Component(String);

impl Component {
    /// Validates `name`.
    pub(crate) fn try_new(name: &str) -> Result<Self, InitError> {
        let mut chars = name.chars();
        let first = chars.next().is_some_and(|c| c.is_ascii_lowercase());
        let rest = chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if first && rest && name.len() <= MAX_COMPONENT_LEN {
            Ok(Self(name.to_owned()))
        } else {
            Err(InitError::Component)
        }
    }

    /// Path of file `index` in `dir`: 0 is the active file, `k ≥ 1` the k-th newest rotated.
    pub(crate) fn path(&self, dir: &Path, index: usize) -> PathBuf {
        if index == 0 {
            dir.join(format!("{}.jsonl", self.0))
        } else {
            dir.join(format!("{}.{index}.jsonl", self.0))
        }
    }
}
