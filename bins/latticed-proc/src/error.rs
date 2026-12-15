use lattice_proc_ipc::{ErrorCode, Reply};
use lattice_proc_state::StateError;

/// Stable daemon message strings of LP-20 used outside `StateError`.
pub(crate) const MSG_NO_SUCH_PROC: &str = "proc.no_such_proc";
/// Malformed welcome message before the client's first `Hello`.
pub(crate) const MSG_BAD_VALUE: &str = "proc.bad_value";
/// Journal busy string used by a second in-flight `Input` frame.
pub(crate) const MSG_BUSY: &str = "proc.busy";
/// Unknown message type reply text (LP-17 leaves the string open).
pub(crate) const MSG_UNSUPPORTED: &str = "proc.unsupported";
/// Daemon OS spawn failure text (LP-31 leaves the string open beyond `proc.slots`).
pub(crate) const MSG_SPAWN: &str = "proc.spawn";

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

/// Maps a sans-IO state error to its wire `Error` reply (LP-20).
pub(crate) fn state_reply(error: StateError) -> Reply {
    Reply::Error {
        code: error.wire_code(),
        msg: error.message().to_owned(),
    }
}

/// Builds an `Error` reply with a stable message string.
pub(crate) fn error_reply(code: ErrorCode, msg: &str) -> Reply {
    Reply::Error {
        code,
        msg: msg.to_owned(),
    }
}
