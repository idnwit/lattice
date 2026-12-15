//! Manifest query action list validation of MF-30 and MF-31.

use crate::error::PackageError;
use lattice_wasm_runtime::{MAX_MANIFEST_QUERIES, validate_action_segment};

/// Validates the canonical `queries` list.
///
/// # Errors
///
/// [`PackageError::InvalidQuery`], [`PackageError::UnsortedQueries`], or
/// [`PackageError::DuplicateQuery`].
pub fn validate_queries(queries: &[String]) -> Result<(), PackageError> {
    if queries.len() > MAX_MANIFEST_QUERIES {
        return Err(PackageError::InvalidQuery);
    }
    for query in queries {
        if validate_action_segment(query).is_err() {
            return Err(PackageError::InvalidQuery);
        }
    }
    if !queries.windows(2).all(|pair| pair[0] <= pair[1]) {
        return Err(PackageError::UnsortedQueries);
    }
    if queries.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(PackageError::DuplicateQuery);
    }
    Ok(())
}
