#![doc = include_str!("../README.md")]

mod bounds;
mod capabilities;
mod error;
mod id;
mod manifest;
mod package;
mod pattern;
mod queries;
mod rpc;
mod select;
mod settings;
mod spawn;

#[cfg(test)]
mod rpc_tests;
#[cfg(test)]
mod tests;

pub use bounds::{
    MAX_EFFECT_PAYLOAD_BYTES, MAX_MANIFEST_QUERIES, MAX_PACKAGE_BYTES, MAX_PATTERN_BYTES,
    MAX_PATTERN_DEPTH, MAX_PROCESS_EVENT_BYTES, MAX_PTY_COLS, MAX_PTY_ROWS,
    MAX_QUERY_RESPONSE_BYTES, MAX_SETTING_NAME_BYTES, MAX_SETTING_TEXT_BYTES, MAX_SETTING_VALUES,
    MAX_SETTINGS_SNAPSHOT_BYTES, MAX_SPAWN_ARG_BYTES, MAX_SPAWN_ARGS, MAX_SPAWN_ENV_BYTES,
    MAX_SPAWN_ENV_VARS, MAX_SPAWN_NAME_BYTES, MAX_SPAWN_TEMPLATES, PKG_FETCH_DEADLINE,
    PKG_MAX_CACHE_BYTES, PKG_MAX_CACHED_PACKAGES, PKG_MAX_INVENTORY, PROC_HOST_QUEUE_LEN,
    PROC_INPUT_QUEUE_MAX_BYTES, PROC_OUTPUT_CHUNK_MAX_BYTES, PROC_OUTPUT_TAIL_MAX_BYTES,
    PROC_SLOTS,
};
pub use capabilities::{
    CapabilityDecl, ResourcePrefix, canonicalize_resource, canonicalize_target,
    validate_capability_order, validate_capability_rules, validate_capability_rules_for_api,
};
pub use error::PackageError;
pub use id::{PACKAGE_ID_LEN, PackageId};
pub use manifest::{
    EXTENSION_POINTS, InstanceMode, Manifest, Runner, api_supports_async_capabilities,
    api_supports_capabilities, api_supports_declarations, api_supports_timer,
};
pub use package::Package;
pub use queries::validate_queries;
pub use rpc::{
    GetRequest, GetResponse, InventoryRequest, InventoryResponse, METHOD_GET, METHOD_INVENTORY,
    PkgCodecError, PkgError, decode_canonical, encode_canonical,
};
pub use select::select;
pub use settings::{
    SettingDecl, SettingEntry, SettingScope, SettingType, SettingValue, SettingsSnapshot,
    validate_setting_order, validate_setting_rules, validate_settings,
};
pub use spawn::{
    SpawnTemplate, validate_spawn_order, validate_spawn_rules, validate_spawn_templates,
};
