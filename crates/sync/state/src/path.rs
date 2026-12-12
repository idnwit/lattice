use serde::{Deserialize, Serialize};

/// One path segment (SP-80 variant order): a map key or object field, or a
/// numeric list position.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Segment {
    /// Map key or object field name.
    Key(String),
    /// Numeric list position.
    Index(u32),
}

impl Segment {
    /// Convenience constructor for a key segment.
    pub fn key(key: &str) -> Self {
        Self::Key(key.to_owned())
    }
}

/// Ordered path from the tree root; an empty path targets the root (SP-43).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Path {
    segments: Vec<Segment>,
}

impl Path {
    /// Wraps `segments` without validating; use [`crate::validate::validate_path`]
    /// at every wire and apply boundary.
    pub fn new(segments: Vec<Segment>) -> Self {
        Self { segments }
    }

    /// The root path.
    pub fn root() -> Self {
        Self::default()
    }

    /// The ordered segments.
    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }
}
