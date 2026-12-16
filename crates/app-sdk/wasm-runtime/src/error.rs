use lattice_sync_state::SyncStateError;
use thiserror::Error;

/// Validation, canonical-encoding, or invocation-order failure of the WASM
/// runtime contract.
///
/// Variants never carry guest payloads. Stable machine-readable codes are
/// available through [`WasmRuntimeError::code`].
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum WasmRuntimeError {
    /// Bytes are malformed, trailing, or non-canonical postcard.
    #[error("encoding is not canonical postcard")]
    Decode,
    /// A byte or count bound is violated.
    #[error("bound violated: {what}")]
    Bound {
        /// Stable machine-readable bound name.
        what: &'static str,
    },
    /// Schema/ABI v1 `init` received nonzero parameter bytes (WR-30).
    #[error("v1 init params must be exactly zero bytes")]
    NonEmptyInitParams,
    /// A guest-facing action segment is empty.
    #[error("action segment is empty")]
    EmptyMethod,
    /// A guest-facing action segment violates the PM-1 segment grammar.
    #[error("action segment violates PM-1 grammar")]
    InvalidMethodSegment,
    /// An app intent wire method violates the PM-7 structure: fewer than
    /// four segments, a first segment other than `app`, or empty segments.
    #[error("app intent wire method violates PM-7 structure")]
    InvalidWireMethod,
    /// An instance or project reference violates the ID-25 encoding.
    #[error("invalid ID-25 encoding in {field}")]
    InvalidIdEncoding {
        /// Stable machine-readable field name.
        field: &'static str,
    },
    /// State bytes do not decode as a valid canonical complete root node.
    #[error("state bytes do not decode as a valid canonical root node: {0}")]
    InvalidState(#[from] SyncStateError),
    /// A second invocation began while one invocation was active (WR-33).
    #[error("invocation is already active")]
    InvocationBusy,
    /// An invocation finish names an export while no invocation is active.
    #[error("no invocation is active")]
    NoActiveInvocation,
    /// An invocation finish names a different export than its begin.
    #[error("invocation finish does not match the active export")]
    InvocationMismatch,
    /// Viewer `render` or `handle` began before initial `load` completed
    /// (WR-34).
    #[error("viewer load must complete first")]
    ViewerLoadRequired,
    /// A runner export other than `init` or `load` was requested first
    /// (WR-41).
    #[error("runner init or load must be first")]
    RunnerStartRequired,
    /// Runner `init` or `load` was requested after the start export had
    /// already been used (WR-41).
    #[error("runner start export was already used")]
    RunnerStartAlreadyUsed,
    /// Runner `intent` was requested before the initialization or recovery
    /// transaction succeeded (WR-43).
    #[error("runner start transaction has not succeeded")]
    RunnerStartTransactionIncomplete,
    /// A runner export other than `state` was requested after a completed
    /// intent and before its mandatory post-intent state read (WH-9).
    #[error("post-intent runner state read must run next")]
    RunnerIntentStateRequired,
    /// A runner export was requested while the post-intent transaction
    /// ordering boundary was still open.
    #[error("runner intent transaction boundary is still open")]
    RunnerIntentTransactionIncomplete,
    /// A completion outcome cannot occur for the active runner export shape.
    #[error("runner completion outcome does not match the export shape")]
    InvalidRunnerCompletion,
    /// The runner component represented by this order guard is closed.
    #[error("runner instance is closed")]
    RunnerInstanceClosed,
    /// A process reference field is zero (PR-40).
    #[error("invalid process reference: {field} must be nonzero")]
    InvalidProcessRef {
        /// Stable machine-readable field name.
        field: &'static str,
    },
    /// A process terminal size is outside PR-40 bounds.
    #[error("process size is out of range")]
    SizeOutOfRange,
    /// A viewer `query-result` arrived with no matching pending query.
    #[error("query result does not match a pending query")]
    QueryResultMismatch,
    /// A path is not a valid `RelPath` of FS-33.
    #[error("invalid RelPath")]
    InvalidRelPath,
    /// A typed filesystem entry or listing violates FS-34 through FS-36.
    #[error("invalid filesystem entry: {what}")]
    InvalidFsEntry {
        /// Stable machine-readable failure name.
        what: &'static str,
    },
    /// A capability resource target or declaration violates PERM-1 to PERM-12.
    #[error("invalid capability resource")]
    InvalidCapabilityResource,
}

impl WasmRuntimeError {
    /// Stable machine-readable code for logs and cross-crate reporting.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Decode => "wasm_runtime.decode",
            Self::Bound { .. } => "wasm_runtime.bound",
            Self::NonEmptyInitParams => "wasm_runtime.nonempty_init_params",
            Self::EmptyMethod => "wasm_runtime.empty_method",
            Self::InvalidMethodSegment => "wasm_runtime.invalid_method_segment",
            Self::InvalidWireMethod => "wasm_runtime.invalid_wire_method",
            Self::InvalidIdEncoding { .. } => "wasm_runtime.invalid_id_encoding",
            Self::InvalidState(_) => "wasm_runtime.invalid_state",
            Self::InvocationBusy => "wasm_runtime.invocation_busy",
            Self::NoActiveInvocation => "wasm_runtime.no_active_invocation",
            Self::InvocationMismatch => "wasm_runtime.invocation_mismatch",
            Self::ViewerLoadRequired => "wasm_runtime.viewer_load_required",
            Self::RunnerStartRequired => "wasm_runtime.runner_start_required",
            Self::RunnerStartAlreadyUsed => "wasm_runtime.runner_start_already_used",
            Self::RunnerStartTransactionIncomplete => {
                "wasm_runtime.runner_start_transaction_incomplete"
            }
            Self::RunnerIntentStateRequired => "wasm_runtime.runner_intent_state_required",
            Self::RunnerIntentTransactionIncomplete => {
                "wasm_runtime.runner_intent_transaction_incomplete"
            }
            Self::InvalidRunnerCompletion => "wasm_runtime.invalid_runner_completion",
            Self::RunnerInstanceClosed => "wasm_runtime.runner_instance_closed",
            Self::InvalidProcessRef { .. } => "wasm_runtime.invalid_process_ref",
            Self::SizeOutOfRange => "wasm_runtime.size_out_of_range",
            Self::QueryResultMismatch => "wasm_runtime.query_result_mismatch",
            Self::InvalidRelPath => "wasm_runtime.invalid_rel_path",
            Self::InvalidFsEntry { .. } => "wasm_runtime.invalid_fs_entry",
            Self::InvalidCapabilityResource => "wasm_runtime.invalid_capability_resource",
        }
    }
}
