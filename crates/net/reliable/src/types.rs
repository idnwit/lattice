/// Why one side intentionally closes a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseReason {
    /// The peer is not allowed here.
    Refused,
    /// The local side is done with the connection.
    Done,
}

/// Local outbound stream scheduling priority.
///
/// Larger values are scheduled before smaller values. This is a local sender
/// hint, not a wire ordering guarantee.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StreamPriority(i32);

impl StreamPriority {
    /// Interactive input.
    pub const INPUT: Self = Self(100);
    /// Control traffic.
    pub const CONTROL: Self = Self(50);
    /// Ordinary streams.
    pub const NORMAL: Self = Self(0);
    /// Bulk transfer.
    pub const BULK: Self = Self(-100);

    /// Wraps a raw priority value.
    #[must_use]
    pub const fn new(value: i32) -> Self {
        Self(value)
    }

    /// Raw priority value.
    #[must_use]
    pub const fn get(self) -> i32 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn priority_ordering_is_stable() {
        assert!(
            StreamPriority::INPUT > StreamPriority::CONTROL,
            "case=input_control"
        );
        assert!(
            StreamPriority::CONTROL > StreamPriority::NORMAL,
            "case=control_normal"
        );
        assert!(
            StreamPriority::NORMAL > StreamPriority::BULK,
            "case=normal_bulk"
        );
        assert_eq!(StreamPriority::new(17).get(), 17, "case=raw");
    }
}
