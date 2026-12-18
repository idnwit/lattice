use lattice_sync_state::{DomainType, Node, Registry, StreamValidator};

use crate::apply::apply_patch_bytes;
use crate::bounds::{METRICS_DOMAIN_TYPE, METRICS_SCHEMA_VERSION};
use crate::codec::decode_snapshot;

/// Sync domain type implementation for `metrics_history` version 1 (`MXE-1`).
///
/// Both worker owner and deck replica register this same implementation.
/// `validate` strictly decodes and validates canonical snapshot bytes;
/// `apply_patch` runs pure atomic patch apply and returns canonical snapshot bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MetricsHistoryDomain;

impl MetricsHistoryDomain {
    /// Constructs the `metrics_history` v1 domain type implementation.
    pub const fn new() -> Self {
        Self
    }
}

impl DomainType for MetricsHistoryDomain {
    fn type_name(&self) -> &'static str {
        METRICS_DOMAIN_TYPE
    }

    fn version(&self) -> u32 {
        METRICS_SCHEMA_VERSION
    }

    fn validate(&self, payload: &[u8]) -> bool {
        decode_snapshot(payload).is_ok()
    }

    fn apply_patch(&self, state: &[u8], patch: &[u8]) -> Option<Vec<u8>> {
        apply_patch_bytes(state, patch).ok()
    }
}

/// Returns the `metrics_history` v1 [`DomainType`] implementation.
pub const fn metrics_history_domain() -> MetricsHistoryDomain {
    MetricsHistoryDomain::new()
}

/// Whole-tree validator for `/metrics` at schema version 1 (`MXE-2`, `MXE-3`).
///
/// Accepts only a root `Node::Domain` with type `metrics_history` and version
/// `1` whose payload passes [`decode_snapshot`] and every validation rule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MetricsValidatorV1;

impl StreamValidator for MetricsValidatorV1 {
    fn validate(&self, root: &Node) -> bool {
        validate_metrics_v1(root)
    }
}

/// Schema-version-1 whole-tree validation of `/metrics` (`MXE-3`).
pub fn validate_metrics_v1(root: &Node) -> bool {
    let Node::Domain(domain) = root else {
        return false;
    };
    domain.type_name == METRICS_DOMAIN_TYPE
        && domain.version == METRICS_SCHEMA_VERSION
        && decode_snapshot(&domain.payload).is_ok()
}

/// Returns the `/metrics` stream family's schema-version-1 [`Registry`] (`MXE-1`..`MXE-3`).
pub fn metrics_registry_v1() -> Registry {
    Registry::new()
        .with_domain(MetricsHistoryDomain)
        .with_stream_validator(MetricsValidatorV1)
}
