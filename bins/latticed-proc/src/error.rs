/// One fatal `latticed-proc` failure: a stable `code` and operator text
/// (LP-14).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DaemonError {
    code: &'static str,
    message: String,
}

impl DaemonError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// Stable machine-readable class.
    pub(crate) const fn code(&self) -> &'static str {
        self.code
    }

    /// Operator-facing diagnostic text, not part of the stable contract.
    pub(crate) fn message(&self) -> &str {
        &self.message
    }

    /// Argument grammar or value error (LP-14).
    pub(crate) fn usage(message: impl Into<String>) -> Self {
        Self::new("proc.usage", message)
    }

    /// Log or runtime path unusable at start (LP-14).
    pub(crate) fn io(message: impl Into<String>) -> Self {
        Self::new("proc.io", message)
    }

    /// Socket bind failure, live daemon, or peer check failure (LP-14).
    pub(crate) fn socket(message: impl Into<String>) -> Self {
        Self::new("proc.socket", message)
    }

    /// Subreaper, PTY, or other fatal system setup failure (LP-14).
    pub(crate) fn sys(message: impl Into<String>) -> Self {
        Self::new("proc.sys", message)
    }
}
