//! PTY input writing, pending frame tracking, and `InputAck` replies
//! (LP-34, LP-35).

use std::os::fd::OwnedFd;

use lattice_proc_ipc::{ErrorCode, JournalId, ProcRef, Reply};
use lattice_proc_sys::{PtyWrite, write_master};

use crate::error::{MSG_BUSY, MSG_NO_SUCH_PROC, error_reply, state_reply};
use crate::live::{Live, LiveKey};

/// Bytes of the one current `Input` frame still waiting for PTY space
/// (LP-35: the daemon buffers no input beyond that frame).
#[derive(Debug)]
pub(crate) struct PendingInput {
    pub(crate) bytes: Vec<u8>,
    pub(crate) sent: usize,
    pub(crate) waiter: Option<usize>,
}

impl crate::server::Server {
    /// Writes pending input bytes to the PTY; completes with `InputAck` when
    /// all bytes were written (LP-35).
    pub(crate) fn write_pending_input(&mut self, key: LiveKey) {
        let finished = self.children.get_mut(&key).and_then(write_pending);
        let Some((pending, done)) = finished else {
            return;
        };
        let Some(client) = pending.waiter else {
            return;
        };
        let reply = if done {
            input_ack(key.journal, key.proc_ref)
        } else {
            error_reply(ErrorCode::NoSuchProc, MSG_NO_SUCH_PROC)
        };
        self.queue_reply(client, reply);
    }

    /// Writes one `Input` frame to the PTY, replying `InputAck` once all bytes
    /// are written or keeping only the remainder of this frame (LP-35).
    pub(crate) fn input(
        &mut self,
        client: usize,
        journal: JournalId,
        proc_ref: ProcRef,
        bytes: Vec<u8>,
    ) -> Option<Reply> {
        if let Err(error) = self.core.live_process(&journal, proc_ref) {
            return Some(state_reply(error));
        }
        let key = LiveKey { journal, proc_ref };
        let Some(live) = self.children.get_mut(&key) else {
            return Some(error_reply(ErrorCode::NoSuchProc, MSG_NO_SUCH_PROC));
        };
        if live.pending_input.is_some() {
            return Some(error_reply(ErrorCode::Busy, MSG_BUSY));
        }
        let Some(master) = live.master.as_ref() else {
            return Some(error_reply(ErrorCode::NoSuchProc, MSG_NO_SUCH_PROC));
        };
        match attempt_input(master, client, journal, proc_ref, bytes) {
            InputAttempt::Reply(reply) => reply,
            InputAttempt::Pending(frame) => {
                live.pending_input = Some(frame);
                None
            }
        }
    }
}

enum InputAttempt {
    Reply(Option<Reply>),
    Pending(PendingInput),
}

fn input_ack(journal: JournalId, proc_ref: ProcRef) -> Reply {
    Reply::InputAck {
        journal,
        proc: proc_ref.proc(),
        epoch: proc_ref.epoch(),
    }
}

fn write_pending(live: &mut Live) -> Option<(PendingInput, bool)> {
    let Some(master) = live.master.as_ref() else {
        return live.pending_input.take().map(|pending| (pending, false));
    };
    let pending = live.pending_input.as_mut()?;
    let mut closed = false;
    while pending.sent < pending.bytes.len() {
        let Some(rest) = pending.bytes.get(pending.sent..) else {
            break;
        };
        match write_master(master, rest) {
            Ok(PtyWrite::Wrote(0)) | Ok(PtyWrite::WouldBlock) => break,
            Ok(PtyWrite::Wrote(n)) => pending.sent = pending.sent.saturating_add(n),
            Ok(PtyWrite::Closed) | Err(_) => {
                closed = true;
                break;
            }
        }
    }
    let done = pending.sent >= pending.bytes.len();
    if closed || done {
        live.pending_input
            .take()
            .map(|pending| (pending, done && !closed))
    } else {
        None
    }
}

fn attempt_input(
    master: &OwnedFd,
    client: usize,
    journal: JournalId,
    proc_ref: ProcRef,
    bytes: Vec<u8>,
) -> InputAttempt {
    if bytes.is_empty() {
        return InputAttempt::Reply(Some(input_ack(journal, proc_ref)));
    }
    let mut frame = PendingInput {
        bytes,
        sent: 0,
        waiter: Some(client),
    };
    let mut closed = false;
    while frame.sent < frame.bytes.len() {
        let Some(rest) = frame.bytes.get(frame.sent..) else {
            break;
        };
        match write_master(master, rest) {
            Ok(PtyWrite::Wrote(0)) | Ok(PtyWrite::WouldBlock) => break,
            Ok(PtyWrite::Wrote(n)) => frame.sent = frame.sent.saturating_add(n),
            Ok(PtyWrite::Closed) | Err(_) => {
                closed = true;
                break;
            }
        }
    }
    if closed {
        InputAttempt::Reply(Some(error_reply(ErrorCode::NoSuchProc, MSG_NO_SUCH_PROC)))
    } else if frame.sent >= frame.bytes.len() {
        InputAttempt::Reply(Some(input_ack(journal, proc_ref)))
    } else {
        InputAttempt::Pending(frame)
    }
}
