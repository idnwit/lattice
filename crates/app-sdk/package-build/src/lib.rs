#![doc = include_str!("../README.md")]

mod error;
mod manifest;

#[cfg(test)]
mod tests;

use lattice_app_package::Package;

pub use error::BuildError;
pub use manifest::manifest_from_toml;

/// Builds a validated package from an authored TOML manifest and its
/// modules (PP-1, PP-35).
///
/// `runner` is the `runner.wasm` module and `viewer` the `viewer.wasm`
/// module. [`Package::encode`] then yields the canonical package bytes.
///
/// # Errors
///
/// Any [`manifest_from_toml`] error, then the [`Package::try_new`] checks
/// as [`BuildError::Package`].
pub fn build_package(
    manifest_toml: &str,
    runner: Option<Vec<u8>>,
    viewer: Vec<u8>,
) -> Result<Package, BuildError> {
    let manifest = manifest_from_toml(manifest_toml)?;
    Ok(Package::try_new(manifest, runner, viewer)?)
}
