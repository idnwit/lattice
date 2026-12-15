use thiserror::Error;

/// Validation or canonical-encoding failure of one view tree.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ViewTreeError {
    /// Bytes are malformed, trailing, non-canonical, or use a tag outside the
    /// tree's declared vocabulary version.
    #[error("encoding is not canonical postcard")]
    Decode,
    /// A count, string, or serialized-size bound is violated.
    #[error("bound violated: {what}")]
    Bound {
        /// Stable machine-readable bound name.
        what: &'static str,
    },
    /// A node key is empty.
    #[error("node key is empty")]
    EmptyKey,
    /// Two nodes share one key.
    #[error("node keys are not unique")]
    DuplicateKey,
    /// The tree does not contain exactly one root.
    #[error("tree does not contain exactly one root")]
    RootCount,
    /// A parent key is absent or does not name an earlier node.
    #[error("parent does not reference an earlier node")]
    ParentOrder,
    /// A parent is not a column or row container.
    #[error("parent is not a column or row container")]
    ParentNotContainer,
    /// The deepest parent chain exceeds the tree depth bound.
    #[error("tree depth bound violated")]
    Depth,
    /// A run text is empty.
    #[error("run text is empty")]
    RunEmpty,
    /// A run text does not satisfy the cell concatenation rules.
    #[error("invalid run: {what}")]
    InvalidRun {
        /// Stable rule name.
        what: &'static str,
    },
    /// Adjacent runs share identical tone, background, and attributes.
    #[error("adjacent runs have identical style")]
    AdjacentRuns,
    /// A run cell contains a control character.
    #[error("cell contains a control character")]
    ControlCharacter,
    /// Run attributes set a reserved bit.
    #[error("run attributes set a reserved bit")]
    InvalidAttrs,
    /// A tone is invalid or not allowed in its widget.
    #[error("tone is invalid")]
    InvalidTone,
    /// A terminal widget fails a geometry or cursor rule.
    #[error("invalid terminal: {what}")]
    InvalidTerminal {
        /// Stable rule name.
        what: &'static str,
    },
    /// A host-view kind does not match the kind shape.
    #[error("invalid host-view kind")]
    InvalidHostViewKind,
}

impl ViewTreeError {
    /// Stable machine-readable code for logs and cross-crate reporting.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Decode => "view_tree.decode",
            Self::Bound { .. } => "view_tree.bound",
            Self::EmptyKey => "view_tree.empty_key",
            Self::DuplicateKey => "view_tree.duplicate_key",
            Self::RootCount => "view_tree.root_count",
            Self::ParentOrder => "view_tree.parent_order",
            Self::ParentNotContainer => "view_tree.parent_not_container",
            Self::Depth => "view_tree.depth",
            Self::RunEmpty => "view_tree.run_empty",
            Self::InvalidRun { .. } => "view_tree.invalid_run",
            Self::AdjacentRuns => "view_tree.adjacent_runs",
            Self::ControlCharacter => "view_tree.control_character",
            Self::InvalidAttrs => "view_tree.invalid_attrs",
            Self::InvalidTone => "view_tree.invalid_tone",
            Self::InvalidTerminal { .. } => "view_tree.invalid_terminal",
            Self::InvalidHostViewKind => "view_tree.invalid_host_view_kind",
        }
    }
}
