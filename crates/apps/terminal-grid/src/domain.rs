use lattice_sync_state::{DomainType, Registry};

use crate::apply::{apply_patch_bytes, apply_patch_v2_bytes};
use crate::codec::decode_snapshot;

/// Domain type name of the terminal visible screen (`dev.lattice.terminal.grid_screen`).
pub const GRID_SCREEN_TYPE_NAME: &str = "dev.lattice.terminal.grid_screen";
/// Domain type version 1 of `GridScreen`.
pub const GRID_SCREEN_VERSION: u32 = 1;
/// Domain type version 2 of `GridScreen` (framed `H_zdict` patch payload).
pub const GRID_SCREEN_V2_VERSION: u32 = 2;

/// Sync domain type implementation for `GridScreen` version 1.
///
/// Owner and replica register this same implementation (GSE-3). `validate`
/// strictly decodes and validates a canonical snapshot; `apply_patch` runs
/// the pure atomic patch apply and returns the canonical new snapshot bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GridScreenDomain;

impl GridScreenDomain {
    /// Constructs the domain type implementation.
    pub const fn new() -> Self {
        Self
    }
}

impl DomainType for GridScreenDomain {
    fn type_name(&self) -> &'static str {
        GRID_SCREEN_TYPE_NAME
    }

    fn version(&self) -> u32 {
        GRID_SCREEN_VERSION
    }

    fn validate(&self, payload: &[u8]) -> bool {
        decode_snapshot(payload).is_ok()
    }

    fn apply_patch(&self, state: &[u8], patch: &[u8]) -> Option<Vec<u8>> {
        apply_patch_bytes(state, patch).ok()
    }
}

/// Returns the `GridScreen` domain type implementation.
pub const fn grid_screen_domain() -> GridScreenDomain {
    GridScreenDomain
}

/// Sync domain type implementation for `GridScreen` version 2 (framed patch compression).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GridScreenDomainV2;

impl GridScreenDomainV2 {
    /// Constructs the domain type v2 implementation.
    pub const fn new() -> Self {
        Self
    }
}

impl DomainType for GridScreenDomainV2 {
    fn type_name(&self) -> &'static str {
        GRID_SCREEN_TYPE_NAME
    }

    fn version(&self) -> u32 {
        GRID_SCREEN_V2_VERSION
    }

    fn validate(&self, payload: &[u8]) -> bool {
        decode_snapshot(payload).is_ok()
    }

    fn apply_patch(&self, state: &[u8], patch: &[u8]) -> Option<Vec<u8>> {
        apply_patch_v2_bytes(state, patch).ok()
    }
}

/// Returns the `GridScreen` version 2 domain type implementation.
pub const fn grid_screen_domain_v2() -> GridScreenDomainV2 {
    GridScreenDomainV2
}

/// Returns a sync registry containing `GridScreen` v1 and v2 domain types.
///
/// The terminal stream family composes this domain with its object schemas
/// and whole-tree validator separately.
pub fn grid_screen_registry() -> Registry {
    Registry::new()
        .with_domain(GridScreenDomain)
        .with_domain(GridScreenDomainV2)
}
