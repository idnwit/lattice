#![doc = include_str!("../README.md")]

// The crate's only unsafe code: the private raw module wraps every OS call
// that needs unsafe. Every hand-written unsafe block inside it carries a
// SAFETY comment. Keep this module the single item-scoped allow.
#[allow(
    unsafe_code,
    reason = "isolated OS boundary: PTY spawn pre_exec and stop-signal plumbing"
)]
mod raw;

mod poll;
mod process;
mod pty;
mod signals;
mod socket;

pub use poll::{PollFd, PollFlags, poll};
pub use process::{
    ChildStatus, SessionProcess, processes_in_sessions, reap_any_nonblocking, set_child_subreaper,
    signal_process, signal_process_group,
};
pub use pty::{Child, PtyRead, PtyWrite, SpawnRequest, read_master, resize, spawn, write_master};
pub use signals::StopSignals;
pub use socket::{bind_socket, peer_allowed, send_nosignal};
