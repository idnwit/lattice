//! Canonical package bytes of PP-32 through PP-37 and PKR-15.

use crate::bounds::MAX_PACKAGE_BYTES;
use crate::error::PackageError;
use crate::id::PackageId;
use crate::manifest::{Manifest, Runner};

mod wire;

/// A validated package: one manifest, one optional runner module, and one
/// viewer module (PP-1).
///
/// Every value satisfies MF-6 and fits [`MAX_PACKAGE_BYTES`] when encoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    manifest: Manifest,
    runner: Option<Vec<u8>>,
    viewer: Vec<u8>,
}

impl Package {
    /// Builds a package from a validated manifest and its module bytes.
    ///
    /// # Errors
    ///
    /// - [`PackageError::RunnerMismatch`] when `runner` presence breaks MF-6.
    /// - [`PackageError::TooLarge`] when the canonical bytes exceed
    ///   [`MAX_PACKAGE_BYTES`] (PKR-15).
    pub fn try_new(
        manifest: Manifest,
        runner: Option<Vec<u8>>,
        viewer: Vec<u8>,
    ) -> Result<Self, PackageError> {
        check_runner_module(manifest.runner(), runner.is_some())?;
        let package = Self {
            manifest,
            runner,
            viewer,
        };
        if package.encode().len() > MAX_PACKAGE_BYTES {
            return Err(PackageError::TooLarge);
        }
        Ok(package)
    }

    /// Decodes canonical package bytes and validates the whole package.
    ///
    /// The bytes must re-encode to themselves (PP-37), so trailing bytes,
    /// non-minimal varints, and non-canonical manifest text all fail. The
    /// manifest layout is selected by the decoded `api` version: 1.0.0 uses
    /// the frozen base layout and 1.1.0+ appends capabilities (MF-8, MF-29).
    ///
    /// # Errors
    ///
    /// [`PackageError::TooLarge`], [`PackageError::Malformed`], or
    /// [`PackageError::NonCanonical`] for the byte form, then the first
    /// failed manifest or package check (MF-19).
    pub fn decode(bytes: &[u8]) -> Result<Self, PackageError> {
        if bytes.len() > MAX_PACKAGE_BYTES {
            return Err(PackageError::TooLarge);
        }
        wire::decode(bytes)
    }

    /// Decodes package bytes received for `expected` (PKR-12): the hash
    /// check of PP-14 first, then [`Package::decode`].
    ///
    /// # Errors
    ///
    /// [`PackageError::HashMismatch`], then any [`Package::decode`] error.
    pub fn decode_verified(bytes: &[u8], expected: &PackageId) -> Result<Self, PackageError> {
        if PackageId::of_bytes(bytes) != *expected {
            return Err(PackageError::HashMismatch);
        }
        Self::decode(bytes)
    }

    /// The canonical package bytes (PP-32).
    pub fn encode(&self) -> Vec<u8> {
        wire::encode(&self.manifest, self.runner.as_ref(), &self.viewer)
    }

    /// The package identifier: blake3 of the canonical bytes (PP-2, PP-33).
    pub fn id(&self) -> PackageId {
        PackageId::of_bytes(&self.encode())
    }

    /// The manifest.
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The `runner.wasm` module, present exactly when `runner` is `wasm`.
    pub fn runner(&self) -> Option<&[u8]> {
        self.runner.as_deref()
    }

    /// The `viewer.wasm` module.
    pub fn viewer(&self) -> &[u8] {
        &self.viewer
    }
}

/// MF-6: the runner module is present exactly when `runner` is `wasm`.
fn check_runner_module(runner: Runner, module_present: bool) -> Result<(), PackageError> {
    if (runner == Runner::Wasm) != module_present {
        return Err(PackageError::RunnerMismatch);
    }
    Ok(())
}
