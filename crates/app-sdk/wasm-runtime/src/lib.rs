#![doc = include_str!("../README.md")]

mod async_capability;
mod bounds;
mod capability;
mod error;
mod fs;
mod intent_result;
mod intent_stream;
mod lifecycle;
mod process;
mod runner_order;
mod types;
mod validate;
mod wire_method;
mod wit;

#[cfg(test)]
mod tests;

pub use async_capability::{
    AccessMode, CapabilityResource, ExportStage, FsAuthError, FsAuthorization, NetAuthError,
    NetAuthorization, NetError, NetRequired, NetTarget, OpenMode, RemoveMode, ResourceLevel,
    SeekWhence, TimerError, TimerGrant, TimerPolicy, TimerPort, authorize_fs, authorize_net,
    canonicalize_fs_target, canonicalize_net_host, format_net_target, parse_net_target,
    validate_fs_target, validate_resource,
};
pub use bounds::{
    CAPABILITY_TARGET_MAX_BYTES, DIR_LISTING_MAX_ENTRIES, ENVELOPE_HEADROOM_BYTES, MAX_ACTIONS,
    MAX_CALL_FUEL, MAX_CALL_TIME_MS, MAX_CAPABILITY_RESOURCES, MAX_CONSECUTIVE_RUNNER_FAILURES,
    MAX_EFFECT_PAYLOAD_BYTES, MAX_ERROR_BYTES, MAX_ETAG_BYTES, MAX_GUEST_MEMORY_BYTES,
    MAX_INTENT_BYTES, MAX_MANIFEST_QUERIES, MAX_METHOD_BYTES, MAX_OPEN_HANDLES, MAX_PARAMS_BYTES,
    MAX_PROCESS_EVENT_BYTES, MAX_PTY_COLS, MAX_PTY_ROWS, MAX_QUERY_RESPONSE_BYTES,
    MAX_SETTING_NAME_BYTES, MAX_SETTING_TEXT_BYTES, MAX_SETTING_VALUES,
    MAX_SETTINGS_SNAPSHOT_BYTES, MAX_SNAPSHOT_BYTES, MAX_SPAWN_ARG_BYTES, MAX_SPAWN_ARGS,
    MAX_SPAWN_ENV_BYTES, MAX_SPAWN_ENV_VARS, MAX_SPAWN_NAME_BYTES, MAX_SPAWN_TEMPLATES,
    MAX_STATE_BYTES, MAX_TRANSFER_CHUNK_BYTES, MAX_VIEWER_TRAPS, NET_HOST_MAX_BYTES,
    PROC_HOST_QUEUE_LEN, PROC_INPUT_QUEUE_MAX_BYTES, PROC_INPUT_RESERVE_BYTES,
    PROC_OUTPUT_CHUNK_MAX_BYTES, PROC_OUTPUT_TAIL_MAX_BYTES, PROC_SLOTS, RELPATH_MAX_BYTES,
    TEXT_READ_MAX_BYTES, TIMER_DEFAULT_MAX_ACTIVE, TIMER_MIN_INTERVAL_FLOOR_MS, WRITE_MAX_BYTES,
};
pub use capability::{
    EffectCall, NotifyEffect, encode_notify, encode_string, parse_effect_call,
    validate_effect_call, validate_query_call, validate_query_response,
    validate_settings_snapshot_bytes, validate_state_delta_bytes,
};
pub use error::WasmRuntimeError;
pub use fs::{
    DirListing, EntryKind, FsEntry, FsError, FsUsage, RelPath, validate_entry_name,
    validate_read_text, validate_rel_path,
};
pub use intent_result::{IntentResult, decode_intent_result, encode_intent_result};
pub use intent_stream::{IntentFrame, IntentReply};
pub use lifecycle::{ViewerExport, ViewerInvocationOrder};
pub use process::{
    ExitStatus, ProcExit, ProcOutput, ProcRef, ProcResize, ProcessError, ProcessEvent, Signal,
    Size, decode_process_event, encode_process_event, validate_process_event,
    validate_process_write,
};
pub use runner_order::{RunnerCompletion, RunnerExport, RunnerInvocationOrder, RunnerStage};
pub use types::{
    Action, FIRST_REJECTED_WIT_VERSION, FailureClass, MIN_ACCEPTED_WIT_VERSION, PackageVersion,
    RenderEnv, V1_1_WIT_VERSION, V1_2_WIT_VERSION, V1_3_WIT_VERSION, V1_4_WIT_VERSION, World,
};
pub use validate::{
    decode_state_bytes, validate_action_segment, validate_actions, validate_guest_error,
    validate_handle_event_bytes, validate_init_params_v1, validate_intent, validate_render_env,
    validate_state_bytes,
};
pub use wire_method::{AppIntentMethod, is_valid_app_id, parse_app_intent_method};
pub use wit::{
    APP_WIT_1_1_0, APP_WIT_1_2_0, APP_WIT_1_3_0, APP_WIT_1_4_0, APP_WIT_V1, APP_WIT_V1_1,
    APP_WIT_V1_2, APP_WIT_V1_3, APP_WIT_V1_4,
};
