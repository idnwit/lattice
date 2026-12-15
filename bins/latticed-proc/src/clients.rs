use crate::error::{MSG_BAD_VALUE, MSG_UNSUPPORTED, error_reply};
use crate::limits::{PROC_MAX_CLIENT_REPLY_BYTES, READ_CHUNK_BYTES};
use lattice_proc_ipc::{ErrorCode, PROTOCOL_VERSION, Reply, Request, decode_request, encode_reply};
use lattice_proc_wire::{Frame, FrameDecoder, FrameError};
use std::io::{self, Read as _};
use std::os::unix::net::UnixStream;

/// One connected local client and its bounded outbound queue.
pub(crate) struct Client {
    pub(crate) sock: UnixStream,
    pub(crate) decoder: FrameDecoder,
    pub(crate) out: Vec<u8>,
    pub(crate) hello: bool,
    pub(crate) close_after_flush: bool,
}

/// Outcome of handling one decoded frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrameOutcome {
    Continue,
    Stop,
}

impl Client {
    /// Wraps a nonblocking accepted connection.
    pub(crate) fn new(sock: UnixStream) -> Self {
        Self {
            sock,
            decoder: FrameDecoder::new(),
            out: Vec::new(),
            hello: false,
            close_after_flush: false,
        }
    }
}

enum ReadOutcome {
    Read,
    Closed,
}

enum Decoded {
    Frame(Frame),
    NeedMore,
    Failed(FrameError),
    Busy,
}

impl crate::server::Server {
    /// Reads available bytes from client `idx` and handles every complete frame.
    pub(crate) fn read_client(&mut self, idx: usize) {
        match self.read_client_bytes(idx) {
            ReadOutcome::Read => {}
            ReadOutcome::Closed => {
                self.disconnect(idx);
                return;
            }
        }
        loop {
            match self.next_client_frame(idx) {
                Decoded::Busy => return,
                Decoded::NeedMore => break,
                Decoded::Failed(error) => {
                    self.reject_with_close(idx, ErrorCode::Malformed, error.code());
                    break;
                }
                Decoded::Frame(frame) => {
                    if self.handle_frame(idx, &frame) == FrameOutcome::Stop {
                        break;
                    }
                }
            }
        }
    }

    fn read_client_bytes(&mut self, idx: usize) -> ReadOutcome {
        let mut buf = [0_u8; READ_CHUNK_BYTES];
        let Some(Some(client)) = self.clients.get_mut(idx) else {
            return ReadOutcome::Closed;
        };
        if client.close_after_flush {
            return ReadOutcome::Closed;
        }
        match client.sock.read(&mut buf) {
            Ok(0) => ReadOutcome::Closed,
            Ok(n) => {
                let Some(chunk) = buf.get(..n) else {
                    return ReadOutcome::Closed;
                };
                client.decoder.push(chunk);
                ReadOutcome::Read
            }
            Err(error)
                if error.kind() == io::ErrorKind::WouldBlock
                    || error.kind() == io::ErrorKind::Interrupted =>
            {
                ReadOutcome::Read
            }
            Err(_) => ReadOutcome::Closed,
        }
    }

    fn next_client_frame(&mut self, idx: usize) -> Decoded {
        let Some(Some(client)) = self.clients.get_mut(idx) else {
            return Decoded::Busy;
        };
        if client.close_after_flush {
            return Decoded::Busy;
        }
        match client.decoder.next_frame() {
            Ok(Some(frame)) => Decoded::Frame(frame),
            Ok(None) => Decoded::NeedMore,
            Err(error) => Decoded::Failed(error),
        }
    }

    /// Validates the `Hello` handshake (LP-18) and dispatches one request.
    pub(crate) fn handle_frame(&mut self, idx: usize, frame: &Frame) -> FrameOutcome {
        let hello_done = matches!(self.clients.get(idx), Some(Some(client)) if client.hello);
        if hello_done {
            self.handle_authed_frame(idx, frame)
        } else {
            self.handle_hello_frame(idx, frame)
        }
    }

    fn handle_hello_frame(&mut self, idx: usize, frame: &Frame) -> FrameOutcome {
        match decode_request(frame) {
            Ok(Some(Request::Hello { .. })) => {
                let Some(Some(client)) = self.clients.get_mut(idx) else {
                    return FrameOutcome::Stop;
                };
                client.hello = true;
                self.hello_outcome(idx)
            }
            Ok(_) => {
                self.reject_with_close(idx, ErrorCode::Malformed, MSG_BAD_VALUE);
                FrameOutcome::Stop
            }
            Err(error) => {
                self.reject_with_close(idx, ErrorCode::Malformed, error.code());
                FrameOutcome::Stop
            }
        }
    }

    fn handle_authed_frame(&mut self, idx: usize, frame: &Frame) -> FrameOutcome {
        match decode_request(frame) {
            Ok(Some(Request::Hello { .. })) => self.hello_outcome(idx),
            Ok(Some(request)) => match self.dispatch(idx, request) {
                Some(reply) => {
                    if self.queue_reply(idx, reply) {
                        FrameOutcome::Continue
                    } else {
                        FrameOutcome::Stop
                    }
                }
                None => FrameOutcome::Continue,
            },
            Ok(None) => {
                let reply = error_reply(ErrorCode::Unsupported, MSG_UNSUPPORTED);
                if self.queue_reply(idx, reply) {
                    FrameOutcome::Continue
                } else {
                    FrameOutcome::Stop
                }
            }
            Err(error) => {
                self.reject_with_close(idx, ErrorCode::Malformed, error.code());
                FrameOutcome::Stop
            }
        }
    }

    fn hello_outcome(&mut self, idx: usize) -> FrameOutcome {
        let reply = Reply::Hello {
            version: PROTOCOL_VERSION,
            features: 0,
        };
        if self.queue_reply(idx, reply) {
            FrameOutcome::Continue
        } else {
            FrameOutcome::Stop
        }
    }

    /// Queues an `Error{malformed}` reply and marks the client to close after
    /// it flushes (LP-17).
    fn reject_with_close(&mut self, idx: usize, code: ErrorCode, msg: &str) {
        if self.queue_reply(idx, error_reply(code, msg))
            && let Some(Some(client)) = self.clients.get_mut(idx)
        {
            client.close_after_flush = true;
        }
    }

    /// Encodes and queues one reply; disconnects a client whose unread queue
    /// passes `PROC_MAX_CLIENT_REPLY_BYTES` (LP-27).
    pub(crate) fn queue_reply(&mut self, idx: usize, reply: Reply) -> bool {
        let mut disconnect = false;
        let mut queued = false;
        {
            let Some(Some(client)) = self.clients.get_mut(idx) else {
                return false;
            };
            let before = client.out.len();
            match encode_reply(&reply, &mut client.out) {
                Ok(()) => {
                    queued = true;
                    if client.out.len() > PROC_MAX_CLIENT_REPLY_BYTES {
                        disconnect = true;
                    }
                }
                Err(error) => {
                    client.out.truncate(before);
                    tracing::warn!(code = error.code(), "reply encode failed");
                    disconnect = true;
                }
            }
        }
        if disconnect {
            self.disconnect(idx);
            false
        } else {
            queued
        }
    }

    /// Flushes every client's queued bytes; returns whether any byte was written.
    pub(crate) fn flush_clients(&mut self) -> bool {
        let count = self.clients.len();
        let mut wrote = false;
        for idx in 0..count {
            if self.flush_client(idx) {
                wrote = true;
            }
        }
        wrote
    }

    /// Writes as much queued output as the client socket takes without
    /// blocking; disconnects on error, over-threshold queue, or completed
    /// close-after-flush.
    pub(crate) fn flush_client(&mut self, idx: usize) -> bool {
        match self.flush_action(idx) {
            FlushAction::Disconnect => {
                self.disconnect(idx);
                false
            }
            FlushAction::Wrote(wrote) => wrote,
            FlushAction::Idle => false,
        }
    }

    fn flush_action(&mut self, idx: usize) -> FlushAction {
        let Some(Some(client)) = self.clients.get_mut(idx) else {
            return FlushAction::Idle;
        };
        if client.out.is_empty() {
            return if client.close_after_flush {
                FlushAction::Disconnect
            } else {
                FlushAction::Idle
            };
        }
        let wrote = match write_out(client) {
            WriteOutcome::Disconnect => return FlushAction::Disconnect,
            WriteOutcome::Wrote(wrote) => wrote,
        };
        let oversized = client.out.len() > PROC_MAX_CLIENT_REPLY_BYTES;
        if oversized || (client.close_after_flush && client.out.is_empty()) {
            FlushAction::Disconnect
        } else {
            FlushAction::Wrote(wrote)
        }
    }

    /// Drops only this client's subscriptions, waits, and pending-input
    /// replies; processes keep running (LP-40, LP-41).
    pub(crate) fn disconnect(&mut self, idx: usize) {
        if !matches!(self.clients.get(idx), Some(Some(_))) {
            return;
        }
        if let Some(slot) = self.clients.get_mut(idx) {
            *slot = None;
        }
        for subs in self.subscriptions.values_mut() {
            subs.remove(&idx);
        }
        self.subscriptions.retain(|_, subs| !subs.is_empty());
        self.pending_waits.retain(|(client, _)| *client != idx);
        for live in self.children.values_mut() {
            if let Some(pending) = live.pending_input.as_mut()
                && pending.waiter == Some(idx)
            {
                pending.waiter = None;
            }
        }
    }
}

enum FlushAction {
    Idle,
    Wrote(bool),
    Disconnect,
}

enum WriteOutcome {
    Wrote(bool),
    Disconnect,
}

fn write_out(client: &mut Client) -> WriteOutcome {
    let mut wrote = false;
    while !client.out.is_empty() {
        match lattice_proc_sys::send_nosignal(&client.sock, &client.out) {
            Ok(0) => return WriteOutcome::Disconnect,
            Ok(n) => {
                client.out.drain(..n);
                wrote = true;
            }
            Err(error)
                if error.kind() == io::ErrorKind::WouldBlock
                    || error.kind() == io::ErrorKind::Interrupted =>
            {
                break;
            }
            Err(_) => return WriteOutcome::Disconnect,
        }
    }
    WriteOutcome::Wrote(wrote)
}
