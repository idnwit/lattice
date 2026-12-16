//! The worker project roots of `docs/specs/app_sdk/04-fs-roots.md`: the
//! canonical root set project creation is confined to (FS-10, PJ-31),
//! with the FS-28 denials applied inside every root.

use std::path::{Path, PathBuf};

/// The resolved worker roots: every entry canonicalized in the FS-8 way
/// at startup (FSR-2, FSR-3), plus the denied-object sources of FS-28 —
/// the Lattice data directory and `~/.ssh` — re-resolved per check by the
/// project and filesystem paths.
///
/// Containment uses the resolved objects, never bare textual comparison
/// (FS-29): a folder is inside when its canonical form equals a canonical
/// root or a path beneath one (FSR-4).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectRoots {
    roots: Vec<PathBuf>,
    denied: Vec<PathBuf>,
}

impl ProjectRoots {
    /// Roots and denied objects, each already canonicalized by the caller.
    #[must_use]
    pub fn new(roots: Vec<PathBuf>, denied: Vec<PathBuf>) -> Self {
        Self { roots, denied }
    }

    /// The denied-object source paths of FS-28, re-resolved per check.
    #[must_use]
    pub(crate) fn denied(&self) -> &[PathBuf] {
        &self.denied
    }

    /// Whether the canonical folder of rows 4 and 5 of PJR-9 lies within
    /// the roots and outside every denied object (row 6).
    pub(crate) fn allows(&self, canonical: &str) -> bool {
        let folder = Path::new(canonical);
        self.roots.iter().any(|root| folder.starts_with(root))
            && !self.denied.iter().any(|denied| {
                folder.starts_with(denied)
                    || denied
                        .canonicalize()
                        .is_ok_and(|resolved| folder.starts_with(&resolved))
            })
    }
}
