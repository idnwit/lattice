//! Canonical package bytes of PP-32 through PP-37 and PKR-15.

use serde::{Deserialize, Serialize};

use crate::bounds::MAX_PACKAGE_BYTES;
use crate::error::PackageError;
use crate::id::PackageId;
use crate::manifest::{InstanceMode, Manifest, Runner};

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
    /// non-minimal varints, and non-canonical manifest text all fail.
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
        let wire: WirePackage = postcard::from_bytes(bytes).map_err(|_| PackageError::Malformed)?;
        if encode_wire(&wire) != bytes {
            return Err(PackageError::NonCanonical);
        }
        let WireManifest {
            id,
            version,
            api,
            instance_mode,
            runner,
            extensions,
        } = wire.manifest;
        let points = extensions.into_iter().map(|entry| entry.point).collect();
        let module_present = wire.runner.is_some();
        let manifest = Manifest::try_new_checked(
            id,
            &version,
            &api,
            instance_mode,
            runner,
            points,
            |runner| check_runner_module(runner, module_present),
        )?;
        Self::try_new(manifest, wire.runner, wire.viewer)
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
        encode_wire(&WirePackage {
            manifest: WireManifest::of(&self.manifest),
            runner: self.runner.clone(),
            viewer: self.viewer.clone(),
        })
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

/// The canonical package record of PP-32, fields in table order.
#[derive(Serialize, Deserialize)]
struct WirePackage {
    manifest: WireManifest,
    runner: Option<Vec<u8>>,
    viewer: Vec<u8>,
}

/// The canonical manifest record of MF-8, fields in table order.
#[derive(Serialize, Deserialize)]
struct WireManifest {
    id: String,
    version: String,
    api: String,
    instance_mode: InstanceMode,
    runner: Runner,
    extensions: Vec<WireExtension>,
}

/// Record `Extension` of MF-11.
#[derive(Serialize, Deserialize)]
struct WireExtension {
    point: String,
}

impl WireManifest {
    fn of(manifest: &Manifest) -> Self {
        Self {
            id: manifest.id().to_owned(),
            version: manifest.version().to_string(),
            api: manifest.api(),
            instance_mode: manifest.instance_mode(),
            runner: manifest.runner(),
            extensions: manifest
                .extension_points()
                .iter()
                .map(|point| WireExtension {
                    point: point.clone(),
                })
                .collect(),
        }
    }
}

/// MF-6: the runner module is present exactly when `runner` is `wasm`.
fn check_runner_module(runner: Runner, module_present: bool) -> Result<(), PackageError> {
    if (runner == Runner::Wasm) != module_present {
        return Err(PackageError::RunnerMismatch);
    }
    Ok(())
}

#[expect(
    clippy::expect_used,
    reason = "postcard serialization into an in-memory Vec is infallible for derived serde types: no IO, no custom serializer errors"
)]
fn encode_wire(wire: &WirePackage) -> Vec<u8> {
    postcard::to_allocvec(wire).expect("serializing to a Vec is infallible")
}
