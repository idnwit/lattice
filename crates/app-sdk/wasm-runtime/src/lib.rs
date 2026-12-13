#![doc = include_str!("../README.md")]

mod bounds;
mod error;
mod intent_result;
mod lifecycle;
mod types;
mod validate;
mod wire_method;
mod wit;

#[cfg(test)]
mod tests;

pub use bounds::{
    ENVELOPE_HEADROOM_BYTES, MAX_ACTIONS, MAX_CALL_FUEL, MAX_CALL_TIME_MS,
    MAX_CONSECUTIVE_RUNNER_FAILURES, MAX_ERROR_BYTES, MAX_GUEST_MEMORY_BYTES, MAX_INTENT_BYTES,
    MAX_METHOD_BYTES, MAX_PARAMS_BYTES, MAX_STATE_BYTES, MAX_VIEWER_TRAPS,
};
pub use error::WasmRuntimeError;
pub use intent_result::{IntentResult, decode_intent_result, encode_intent_result};
pub use lifecycle::{
    RunnerCompletion, RunnerExport, RunnerInvocationOrder, RunnerStage, ViewerExport,
    ViewerInvocationOrder,
};
pub use types::{
    Action, FIRST_REJECTED_WIT_VERSION, FailureClass, MIN_ACCEPTED_WIT_VERSION, PackageVersion,
    RenderEnv, World,
};
pub use validate::{
    decode_state_bytes, validate_action_segment, validate_actions, validate_guest_error,
    validate_handle_event_bytes, validate_init_params_v1, validate_intent, validate_render_env,
    validate_state_bytes,
};
pub use wire_method::{AppIntentMethod, is_valid_app_id, parse_app_intent_method};
pub use wit::APP_WIT_V1;
