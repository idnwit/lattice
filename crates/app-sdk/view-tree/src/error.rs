use thiserror::Error;

/// Validation or canonical-encoding failure of one view tree.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ViewTreeError {
    /// Bytes are malformed, trailing, or non-canonical postcard.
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
        }
    }
}
