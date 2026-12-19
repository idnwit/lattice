//! Canonical 1.4.0 manifest tail encoding and decoding (MF-70 through MF-73).

use lattice_wasm_runtime::{CapabilityResource, TimerPolicy};
use semver::Version;
use serde::{Deserialize, Serialize};

use crate::capabilities::{CAPABILITY_TIMER, CapabilityDecl};
use crate::error::PackageError;
use crate::settings::SettingDecl;
use crate::spawn::SpawnTemplate;

/// One 1.4.0 canonical capability record (MF-71, MF-72).
#[derive(Serialize, Deserialize)]
pub(super) enum WireCapabilityDeclV1_4 {
    Resources {
        name: String,
        resources: Vec<CapabilityResource>,
    },
    Timer {
        name: String,
        min_interval_ms: u64,
        max_active: u32,
    },
}

/// Appended 1.4.0 manifest fields in MF-70 through MF-73 order.
#[derive(Serialize, Deserialize)]
pub(super) struct WireCapabilitiesV1_4 {
    pub(super) spawn: Vec<SpawnTemplate>,
    pub(super) settings: Vec<SettingDecl>,
    pub(super) queries: Vec<String>,
    pub(super) capabilities: Vec<WireCapabilityDeclV1_4>,
    pub(super) tick_interval_ms: Option<u64>,
}

impl WireCapabilitiesV1_4 {
    pub(super) fn of(
        spawn: &[SpawnTemplate],
        settings: &[SettingDecl],
        queries: &[String],
        capabilities: &[CapabilityDecl],
        tick_interval_ms: Option<u64>,
    ) -> Self {
        Self {
            spawn: spawn.to_vec(),
            settings: settings.to_vec(),
            queries: queries.to_vec(),
            capabilities: capabilities
                .iter()
                .map(|capability| match capability.timer_policy() {
                    Some(policy) => WireCapabilityDeclV1_4::Timer {
                        name: capability.name().to_owned(),
                        min_interval_ms: policy.min_interval_ms(),
                        max_active: policy.max_active(),
                    },
                    None => WireCapabilityDeclV1_4::Resources {
                        name: capability.name().to_owned(),
                        resources: capability.resources().to_vec(),
                    },
                })
                .collect(),
            tick_interval_ms,
        }
    }
}

pub(super) fn decode_v1_4_capabilities(
    entries: Vec<WireCapabilityDeclV1_4>,
) -> Result<Vec<CapabilityDecl>, PackageError> {
    entries
        .into_iter()
        .map(|entry| match entry {
            WireCapabilityDeclV1_4::Resources { name, resources } => {
                CapabilityDecl::try_new(name, resources)
            }
            WireCapabilityDeclV1_4::Timer {
                name,
                min_interval_ms,
                max_active,
            } => {
                if name != CAPABILITY_TIMER {
                    return Err(PackageError::InvalidCapability);
                }
                let policy = TimerPolicy::try_new(min_interval_ms, max_active)
                    .map_err(|_| PackageError::InvalidCapability)?;
                CapabilityDecl::timer(policy)
            }
        })
        .collect()
}

pub(super) fn api_uses_v1_4_layout(api: &str) -> bool {
    api.strip_prefix("lattice:app@")
        .and_then(|text| Version::parse(text).ok())
        .is_some_and(|version| {
            version.major == 1
                && version.cmp_precedence(&Version::new(1, 4, 0)) != std::cmp::Ordering::Less
        })
}
