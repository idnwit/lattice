use thiserror::Error;

/// Validation, canonical-encoding, and apply failure of one grid payload.
///
/// Every variant is corruption at a sync domain boundary; variants never
/// carry peer payloads. [`GridError::code`] returns the stable code.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum GridError {
    /// Bytes are malformed, trailing, or non-canonical postcard.
    #[error("encoding is not canonical postcard")]
    Decode,
    /// A byte or count bound is violated.
    #[error("bound violated: {what}")]
    Bound {
        /// Stable machine-readable bound name.
        what: &'static str,
    },
    /// `cols` or `rows` is outside the supported grid bounds.
    #[error("invalid grid size")]
    InvalidSize,
    /// Snapshot rows length differs from `size.rows` (INV-GS-1).
    #[error("snapshot row count does not match size.rows")]
    RowCount,
    /// A row's cells occupy more columns than `size.cols`.
    #[error("row width exceeds size.cols")]
    RowWidth,
    /// Run text is empty.
    #[error("run text is empty")]
    EmptyRun,
    /// Adjacent runs carry identical foreground, background, and attributes.
    #[error("adjacent runs have identical style")]
    RunStyleSplit,
    /// Write runs do not cover exactly the declared span length.
    #[error("write runs do not cover exactly len cells")]
    RunCoverage,
    /// A canonical row ends with a blank default cell.
    #[error("row ends with a blank default cell")]
    TrailingBlank,
    /// Cell text is empty, too long, has a control character, or is invalid.
    #[error("cell text is invalid")]
    InvalidCell,
    /// Attribute bits 5–7 are nonzero.
    #[error("attrs reserved bits are nonzero")]
    ReservedAttrs,
    /// Cursor coordinates are outside the current grid.
    #[error("cursor is out of grid bounds")]
    CursorOutOfRange,
    /// A patch contains no ops.
    #[error("patch has no ops")]
    EmptyPatch,
    /// A patch contains more than `MAX_GRID_PATCH_OPS` ops.
    #[error("patch has too many ops")]
    TooManyOps,
    /// A patch carries `replace` beside another op.
    #[error("replace must be the only op")]
    ReplaceNotAlone,
    /// An op field is structurally malformed (zero length, zero n, bad region).
    #[error("malformed op value")]
    InvalidOp,
    /// An op coordinate, span, or scroll region is outside the current grid.
    #[error("op coordinates or region are out of range")]
    OpOutOfRange,
    /// Adjacent same-style cells concatenate into different clusters.
    #[error("cells cannot be encoded as canonical runs")]
    Unencodable,
}

impl GridError {
    /// Stable machine-readable code for logs and cross-crate reporting.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Decode => "grid.decode",
            Self::Bound { .. } => "grid.bound",
            Self::InvalidSize => "grid.invalid_size",
            Self::RowCount => "grid.row_count",
            Self::RowWidth => "grid.row_width",
            Self::EmptyRun => "grid.empty_run",
            Self::RunStyleSplit => "grid.run_style_split",
            Self::RunCoverage => "grid.run_coverage",
            Self::TrailingBlank => "grid.trailing_blank",
            Self::InvalidCell => "grid.invalid_cell",
            Self::ReservedAttrs => "grid.reserved_attrs",
            Self::CursorOutOfRange => "grid.cursor_out_of_range",
            Self::EmptyPatch => "grid.empty_patch",
            Self::TooManyOps => "grid.too_many_ops",
            Self::ReplaceNotAlone => "grid.replace_not_alone",
            Self::InvalidOp => "grid.invalid_op",
            Self::OpOutOfRange => "grid.op_out_of_range",
            Self::Unencodable => "grid.unencodable",
        }
    }
}
