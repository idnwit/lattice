//! Canonical package wire layout of PP-32 through PP-37 and MF-8.

use lattice_wasm_runtime::CapabilityResource;
use semver::Version;
use serde::{Deserialize, Serialize};

#[path = "wire_v1_4.rs"]
mod v1_4;
use v1_4::{WireCapabilitiesV1_4, api_uses_v1_4_layout, decode_v1_4_capabilities};

use crate::bounds::MAX_PACKAGE_BYTES;
use crate::capabilities::CapabilityDecl;
use crate::error::PackageError;
use crate::manifest::{InstanceMode, Manifest, Runner};
use crate::package::{Package, check_runner_module};
use crate::settings::SettingDecl;
use crate::spawn::SpawnTemplate;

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
/// (MF-39, MF-40). Kept frozen independently of 1.4.0 fields.
#[derive(Serialize, Deserialize)]
struct WireCapabilityDeclV1_3 {
    name: String,
    resources: Vec<CapabilityResource>,
}

/// Appended 1.3.0 manifest fields in MF-8 order with structured resources
/// (MF-39, MF-40).
#[derive(Serialize, Deserialize)]
struct WireCapabilitiesV1_3 {
    spawn: Vec<SpawnTemplate>,
    settings: Vec<SettingDecl>,
    queries: Vec<String>,
    capabilities: Vec<WireCapabilityDeclV1_3>,
}

/// Version-selected manifest tail after the frozen base record.
enum WireTail {
    None,
    V1_1(WireCapabilities),
    V1_2(WireCapabilitiesV1_2),
    V1_3(WireCapabilitiesV1_3),
    V1_4(WireCapabilitiesV1_4),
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
            capabilities: capabilities
                .iter()
                .map(|capability| WireCapabilityDeclV1_3 {
                    name: capability.name().to_owned(),
                    resources: capability.resources().to_vec(),
                })
                .collect(),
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
        let (spawn, settings, queries, capabilities, tick_interval_ms) = match self.tail {
            WireTail::V1_4(tail) => (
                tail.spawn,
                tail.settings,
                tail.queries,
                decode_v1_4_capabilities(tail.capabilities)?,
                tail.tick_interval_ms,
            ),
            WireTail::V1_3(tail) => (
                tail.spawn,
                tail.settings,
                tail.queries,
                tail.capabilities
                    .into_iter()
                    .map(|entry| CapabilityDecl::try_new(entry.name, entry.resources))
                    .collect::<Result<Vec<_>, _>>()?,
                None,
            ),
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
                (tail.spawn, tail.settings, tail.queries, capabilities, None)
            }
            WireTail::V1_1(tail) => (tail.spawn, tail.settings, tail.queries, Vec::new(), None),
            WireTail::None => (Vec::new(), Vec::new(), Vec::new(), Vec::new(), None),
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
            tick_interval_ms,
            |runner| check_runner_module(runner, module_present),
        )?;
        Package::try_new(manifest, self.runner, self.viewer)
    }
}

pub(super) fn decode(bytes: &[u8]) -> Result<Package, PackageError> {
    if bytes.len() > MAX_PACKAGE_BYTES {
        return Err(PackageError::TooLarge);
    }
    let decoded = decode_wire(bytes)?;
    if encode_decoded(&decoded) != bytes {
        return Err(PackageError::NonCanonical);
    }
    decoded.into_validated()
}

fn decode_wire(bytes: &[u8]) -> Result<DecodedWire, PackageError> {
    let (base, rest) = postcard::take_from_bytes::<WireManifestBase>(bytes)
        .map_err(|_| PackageError::Malformed)?;
    let (tail, rest) = if api_uses_v1_4_layout(&base.api) {
        let (tail, rest) = postcard::take_from_bytes::<WireCapabilitiesV1_4>(rest)
            .map_err(|_| PackageError::Malformed)?;
        (WireTail::V1_4(tail), rest)
    } else if api_uses_v1_3_layout(&base.api) {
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

pub(super) fn encode(manifest: &Manifest, runner: Option<&Vec<u8>>, viewer: &[u8]) -> Vec<u8> {
    let base = WireManifestBase::of(manifest);
    let tail = if manifest.uses_v1_4_layout() {
        WireTail::V1_4(WireCapabilitiesV1_4::of(
            manifest.spawn(),
            manifest.settings(),
            manifest.queries(),
            manifest.capabilities(),
            manifest.tick_interval_ms(),
        ))
    } else if manifest.uses_v1_3_layout() {
        WireTail::V1_3(WireCapabilitiesV1_3::of(
            manifest.spawn(),
            manifest.settings(),
            manifest.queries(),
            manifest.capabilities(),
        ))
    } else if manifest.uses_v1_2_layout() {
        WireTail::V1_2(WireCapabilitiesV1_2::of(
            manifest.spawn(),
            manifest.settings(),
            manifest.queries(),
            manifest.capabilities(),
        ))
    } else if manifest.uses_v1_1_layout() {
        WireTail::V1_1(WireCapabilities::of(
            manifest.spawn(),
            manifest.settings(),
            manifest.queries(),
        ))
    } else {
        WireTail::None
    };
    encode_wire(&base, &tail, runner, viewer)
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
        WireTail::V1_4(tail) => out.extend(encode_part(tail)),
    }
    out.extend(encode_part(&runner));
    out.extend(encode_part(&viewer));
    out
}

#[expect(
    clippy::expect_used,
    reason = "postcard serialization into an in-memory Vec is infallible for derived serde types: no IO, no custom serializer errors"
)]
fn encode_part<T: Serialize>(value: &T) -> Vec<u8> {
    postcard::to_allocvec(value).expect("serializing to a Vec is infallible")
}
