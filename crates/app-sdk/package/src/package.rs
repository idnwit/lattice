//! Canonical package bytes of PP-32 through PP-37 and PKR-15.

use semver::Version;
use serde::{Deserialize, Serialize};

use crate::bounds::MAX_PACKAGE_BYTES;
use crate::capabilities::CapabilityDecl;
use crate::error::PackageError;
use crate::id::PackageId;
use crate::manifest::{InstanceMode, Manifest, Runner};
use crate::settings::SettingDecl;
use crate::spawn::SpawnTemplate;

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
        let decoded = decode_wire(bytes)?;
        if encode_decoded(&decoded) != bytes {
            return Err(PackageError::NonCanonical);
        }
        decoded.into_validated()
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
        let manifest = WireManifestBase::of(&self.manifest);
        let tail = if self.manifest.uses_v1_3_layout() {
            WireTail::V1_3(WireCapabilitiesV1_3::of(
                self.manifest.spawn(),
                self.manifest.settings(),
                self.manifest.queries(),
                self.manifest.capabilities(),
            ))
        } else if self.manifest.uses_v1_2_layout() {
            WireTail::V1_2(WireCapabilitiesV1_2::of(
                self.manifest.spawn(),
                self.manifest.settings(),
                self.manifest.queries(),
                self.manifest.capabilities(),
            ))
        } else if self.manifest.uses_v1_1_layout() {
            WireTail::V1_1(WireCapabilities::of(
                self.manifest.spawn(),
                self.manifest.settings(),
                self.manifest.queries(),
            ))
        } else {
            WireTail::None
        };
        encode_wire(&manifest, &tail, self.runner.as_ref(), &self.viewer)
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

/// Frozen base manifest record of MF-8 for both layouts.
#[derive(Serialize, Deserialize)]
struct WireManifestBase {
    id: String,
    version: String,
    api: String,
    instance_mode: InstanceMode,
    runner: Runner,
    extensions: Vec<WireExtension>,
}

/// Appended 1.1.0 manifest fields in MF-8 order.
#[derive(Serialize, Deserialize)]
struct WireCapabilities {
    spawn: Vec<SpawnTemplate>,
    settings: Vec<SettingDecl>,
    queries: Vec<String>,
}

/// Legacy 1.2.0 capability record preserved byte-for-byte (MF-32, MF-29).
#[derive(Serialize, Deserialize)]
struct LegacyCapabilityDecl {
    name: String,
    resources: Vec<String>,
}

/// Appended 1.2.0 manifest fields in MF-8 order.
#[derive(Serialize, Deserialize)]
struct WireCapabilitiesV1_2 {
    spawn: Vec<SpawnTemplate>,
    settings: Vec<SettingDecl>,
    queries: Vec<String>,
    capabilities: Vec<LegacyCapabilityDecl>,
}

/// Appended 1.3.0 manifest fields in MF-8 order with structured resources
/// (MF-39, MF-40).
#[derive(Serialize, Deserialize)]
struct WireCapabilitiesV1_3 {
    spawn: Vec<SpawnTemplate>,
    settings: Vec<SettingDecl>,
    queries: Vec<String>,
    capabilities: Vec<CapabilityDecl>,
}

/// Version-selected manifest tail after the frozen base record.
enum WireTail {
    None,
    V1_1(WireCapabilities),
    V1_2(WireCapabilitiesV1_2),
    V1_3(WireCapabilitiesV1_3),
}

/// Record `Extension` of MF-11.
#[derive(Serialize, Deserialize)]
struct WireExtension {
    point: String,
}

impl WireManifestBase {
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

impl WireCapabilities {
    fn of(spawn: &[SpawnTemplate], settings: &[SettingDecl], queries: &[String]) -> Self {
        Self {
            spawn: spawn.to_vec(),
            settings: settings.to_vec(),
            queries: queries.to_vec(),
        }
    }
}

impl WireCapabilitiesV1_2 {
    fn of(
        spawn: &[SpawnTemplate],
        settings: &[SettingDecl],
        queries: &[String],
        capabilities: &[CapabilityDecl],
    ) -> Self {
        Self {
            spawn: spawn.to_vec(),
            settings: settings.to_vec(),
            queries: queries.to_vec(),
            capabilities: capabilities
                .iter()
                .map(|capability| LegacyCapabilityDecl {
                    name: capability.name().to_owned(),
                    resources: capability.legacy_fs_read_strings(),
                })
                .collect(),
        }
    }
}

impl WireCapabilitiesV1_3 {
    fn of(
        spawn: &[SpawnTemplate],
        settings: &[SettingDecl],
        queries: &[String],
        capabilities: &[CapabilityDecl],
    ) -> Self {
        Self {
            spawn: spawn.to_vec(),
            settings: settings.to_vec(),
            queries: queries.to_vec(),
            capabilities: capabilities.to_vec(),
        }
    }
}

/// Decoded wire fields before manifest validation and canonicality checks.
struct DecodedWire {
    base: WireManifestBase,
    tail: WireTail,
    runner: Option<Vec<u8>>,
    viewer: Vec<u8>,
}

impl DecodedWire {
    fn into_validated(self) -> Result<Package, PackageError> {
        let (spawn, settings, queries, capabilities) = match self.tail {
            WireTail::V1_3(tail) => (tail.spawn, tail.settings, tail.queries, tail.capabilities),
            WireTail::V1_2(tail) => {
                let capabilities = tail
                    .capabilities
                    .into_iter()
                    .map(|legacy| {
                        if legacy.name != crate::capabilities::CAPABILITY_FS_READ {
                            return Err(PackageError::InvalidCapability);
                        }
                        CapabilityDecl::fs_read(legacy.resources)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                (tail.spawn, tail.settings, tail.queries, capabilities)
            }
            WireTail::V1_1(tail) => (tail.spawn, tail.settings, tail.queries, Vec::new()),
            WireTail::None => (Vec::new(), Vec::new(), Vec::new(), Vec::new()),
        };
        let points = self
            .base
            .extensions
            .into_iter()
            .map(|entry| entry.point)
            .collect();
        let module_present = self.runner.is_some();
        let manifest = Manifest::try_new_with_capabilities_checked(
            self.base.id,
            &self.base.version,
            &self.base.api,
            self.base.instance_mode,
            self.base.runner,
            points,
            spawn,
            settings,
            queries,
            capabilities,
            |runner| check_runner_module(runner, module_present),
        )?;
        Package::try_new(manifest, self.runner, self.viewer)
    }
}

fn decode_wire(bytes: &[u8]) -> Result<DecodedWire, PackageError> {
    let (base, rest) = postcard::take_from_bytes::<WireManifestBase>(bytes)
        .map_err(|_| PackageError::Malformed)?;
    let (tail, rest) = if api_uses_v1_3_layout(&base.api) {
        let (tail, rest) = postcard::take_from_bytes::<WireCapabilitiesV1_3>(rest)
            .map_err(|_| PackageError::Malformed)?;
        (WireTail::V1_3(tail), rest)
    } else if api_uses_v1_2_layout(&base.api) {
        let (tail, rest) = postcard::take_from_bytes::<WireCapabilitiesV1_2>(rest)
            .map_err(|_| PackageError::Malformed)?;
        (WireTail::V1_2(tail), rest)
    } else if api_uses_v1_1_layout(&base.api) {
        let (tail, rest) = postcard::take_from_bytes::<WireCapabilities>(rest)
            .map_err(|_| PackageError::Malformed)?;
        (WireTail::V1_1(tail), rest)
    } else {
        (WireTail::None, rest)
    };
    let (runner, rest) =
        postcard::take_from_bytes::<Option<Vec<u8>>>(rest).map_err(|_| PackageError::Malformed)?;
    let (viewer, _trailing) =
        postcard::take_from_bytes::<Vec<u8>>(rest).map_err(|_| PackageError::Malformed)?;
    Ok(DecodedWire {
        base,
        tail,
        runner,
        viewer,
    })
}

fn api_uses_v1_1_layout(api: &str) -> bool {
    api.strip_prefix("lattice:app@")
        .and_then(|text| Version::parse(text).ok())
        .is_some_and(|version| {
            version.major == 1
                && version.cmp_precedence(&Version::new(1, 1, 0)) != std::cmp::Ordering::Less
        })
}

fn api_uses_v1_2_layout(api: &str) -> bool {
    api.strip_prefix("lattice:app@")
        .and_then(|text| Version::parse(text).ok())
        .is_some_and(|version| {
            version.major == 1
                && version.cmp_precedence(&Version::new(1, 2, 0)) != std::cmp::Ordering::Less
        })
}

fn api_uses_v1_3_layout(api: &str) -> bool {
    api.strip_prefix("lattice:app@")
        .and_then(|text| Version::parse(text).ok())
        .is_some_and(|version| {
            version.major == 1
                && version.cmp_precedence(&Version::new(1, 3, 0)) != std::cmp::Ordering::Less
        })
}

fn encode_decoded(decoded: &DecodedWire) -> Vec<u8> {
    encode_wire(
        &decoded.base,
        &decoded.tail,
        decoded.runner.as_ref(),
        &decoded.viewer,
    )
}

fn encode_wire(
    base: &WireManifestBase,
    tail: &WireTail,
    runner: Option<&Vec<u8>>,
    viewer: &[u8],
) -> Vec<u8> {
    let mut out = encode_part(base);
    match tail {
        WireTail::None => {}
        WireTail::V1_1(tail) => out.extend(encode_part(tail)),
        WireTail::V1_2(tail) => out.extend(encode_part(tail)),
        WireTail::V1_3(tail) => out.extend(encode_part(tail)),
    }
    out.extend(encode_part(&runner));
    out.extend(encode_part(&viewer));
    out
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
fn encode_part<T: Serialize>(value: &T) -> Vec<u8> {
    postcard::to_allocvec(value).expect("serializing to a Vec is infallible")
}
