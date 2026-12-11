/// Captured process output of one short-lived command.
///
/// Long-running `relay run` and `node run` commands never produce this value
/// while healthy: they print nothing and park until the process is terminated.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Output {
    stdout: String,
    stderr: String,
}

impl Output {
    /// No output on either stream.
    #[must_use]
    pub(crate) fn none() -> Self {
        Self::default()
    }

    /// Output only on stdout.
    #[must_use]
    pub(crate) fn with_stdout(text: impl Into<String>) -> Self {
        Self {
            stdout: text.into(),
            stderr: String::new(),
        }
    }

    /// Output only on stderr. Used for the non-fatal pairing restart warning.
    #[must_use]
    pub(crate) fn with_stderr(text: impl Into<String>) -> Self {
        Self {
            stdout: String::new(),
            stderr: text.into(),
        }
    }

    /// Exact stdout bytes.
    #[must_use]
    pub(crate) fn stdout(&self) -> &str {
        &self.stdout
    }

    /// Exact stderr bytes.
    #[must_use]
    pub(crate) fn stderr(&self) -> &str {
        &self.stderr
    }
}
