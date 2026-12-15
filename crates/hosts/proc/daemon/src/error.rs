//! Shared daemon message strings and `Error` reply builders (LP-20).

use lattice_proc_ipc::{ErrorCode, Reply};
use lattice_proc_state::StateError;

/// Stable daemon message string for an unknown live process.
pub(crate) const MSG_NO_SUCH_PROC: &str = "proc.no_such_proc";
/// Malformed welcome message before the client's first `Hello`.
pub(crate) const MSG_BAD_VALUE: &str = "proc.bad_value";
/// Journal busy string used by a second in-flight `Input` frame.
pub(crate) const MSG_BUSY: &str = "proc.busy";
/// Unknown message type reply text (LP-17 leaves the string open).
pub(crate) const MSG_UNSUPPORTED: &str = "proc.unsupported";
/// Daemon OS spawn failure text (LP-31 leaves the string open beyond `proc.slots`).
pub(crate) const MSG_SPAWN: &str = "proc.spawn";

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
