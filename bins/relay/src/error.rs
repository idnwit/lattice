/// One fatal relay failure: a stable code (RB-14) and operator-facing text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RelayError {
    code: &'static str,
    message: String,
}

impl RelayError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// Argument grammar or value error (`relay.usage`).
    pub(crate) fn usage(message: impl Into<String>) -> Self {
        Self::new("relay.usage", message)
    }

    /// The listen socket cannot be bound (`relay.bind`).
    pub(crate) fn bind(message: impl Into<String>) -> Self {
        Self::new("relay.bind", message)
    }

    /// Log directory or file unusable at start, or a socket or entropy failure (`relay.io`).
    pub(crate) fn io(message: impl Into<String>) -> Self {
        Self::new("relay.io", message)
    }

    /// Stable machine-readable class.
    pub(crate) const fn code(&self) -> &'static str {
        self.code
    }

    /// Operator-facing diagnostic text; not part of the stable contract.
    pub(crate) fn message(&self) -> &str {
        &self.message
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relay_error_codes_are_exact() {
        let cases = [
            (RelayError::usage("u"), "relay.usage"),
            (RelayError::bind("b"), "relay.bind"),
            (RelayError::io("i"), "relay.io"),
        ];
        for (error, code) in cases {
            assert_eq!(error.code(), code, "case={code}");
        }
    }
}
