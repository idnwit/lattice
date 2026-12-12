use thiserror::Error;

/// Corruption taxonomy of the replicated state tree.
///
/// Every variant is corruption → desync in the sense of
/// `docs/specs/core/04-sync-protocol.md`; variants never carry peer payloads.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum SyncStateError {
    /// Postcard bytes are malformed, trailing, or non-canonical.
    #[error("encoding is not canonical postcard")]
    Decode,
    /// A number payload is NaN (SP-76).
    #[error("NaN is not a valid number")]
    Nan,
    /// A string, key, list, map, path, or batch violates a bound (SP-53).
    #[error("bound violated: {what}")]
    Bound {
        /// Which bound, a stable machine-readable word.
        what: &'static str,
    },
    /// A batch is empty (SP-44).
    #[error("empty op batch")]
    EmptyBatch,
    /// A path segment resolves to no node (SP-21).
    #[error("path segment resolves to no node")]
    PathUnresolved,
    /// Wrong segment kind or wrong op for the node (SP-22).
    #[error("type mismatch at path")]
    TypeMismatch,
    /// A map `remove` names an absent key.
    #[error("removing an absent map key")]
    AbsentKey,
    /// An object op names a field the schema does not define.
    #[error("unknown object field")]
    UnknownField,
    /// An object `clear` names a required or absent field.
    #[error("clearing a required or absent object field")]
    RequiredField,
    /// An object node of a type the registry does not know.
    #[error("unknown object type")]
    UnknownObjectType,
    /// An object node misses a required field or carries a wrong field type.
    #[error("object field type or presence violates the schema")]
    ObjectSchemaViolation,
    /// A string op offset or end is off a char boundary or out of range.
    #[error("string op offset invalid")]
    BadStringOffset,
    /// A list index is out of range.
    #[error("list index out of range")]
    ListOutOfRange,
    /// A domain type name or version is unknown to the registry (SP-41).
    #[error("unknown domain type or version")]
    UnknownDomainType,
    /// A domain snapshot or patch fails its owner's validation (SP-41).
    #[error("invalid domain payload")]
    InvalidDomainPayload,
    /// A complete state tree fails the stream family's whole-tree
    /// validator (SP-116).
    #[error("tree violates the stream-family whole-tree validator")]
    StreamSchemaViolation,
}

impl SyncStateError {
    /// Stable machine-readable code for logs and cross-crate reporting.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Decode => "sync_state.decode",
            Self::Nan => "sync_state.nan",
            Self::Bound { .. } => "sync_state.bound",
            Self::EmptyBatch => "sync_state.empty_batch",
            Self::PathUnresolved => "sync_state.path_unresolved",
            Self::TypeMismatch => "sync_state.type_mismatch",
            Self::AbsentKey => "sync_state.absent_key",
            Self::UnknownField => "sync_state.unknown_field",
            Self::RequiredField => "sync_state.required_field",
            Self::UnknownObjectType => "sync_state.unknown_object_type",
            Self::ObjectSchemaViolation => "sync_state.object_schema",
            Self::BadStringOffset => "sync_state.bad_string_offset",
            Self::ListOutOfRange => "sync_state.list_out_of_range",
            Self::UnknownDomainType => "sync_state.unknown_domain_type",
            Self::InvalidDomainPayload => "sync_state.invalid_domain_payload",
            Self::StreamSchemaViolation => "sync_state.stream_schema",
        }
    }
}
