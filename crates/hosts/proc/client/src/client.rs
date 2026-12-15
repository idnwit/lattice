//! The single-owner daemon client connection and its handshake.

use std::collections::VecDeque;
use std::path::Path;
use std::time::{Duration, Instant};

use lattice_proc_ipc::{PROTOCOL_VERSION, Reply, Request, encode_request, validate_hello};

use crate::error::ClientError;
use crate::io::Transport;

/// Longest wait for a request reply.
pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Longest wait for the startup `Hello` reply.
pub(crate) const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

/// Largest number of decoded stream events buffered before reading pauses.
pub(crate) const EVENT_BUFFER_LEN: usize = 64;

/// Bounded local client for the `latticed-proc` v1 protocol.
pub struct ProcClient {
    pub(crate) transport: Transport,
    pub(crate) events: VecDeque<Reply>,
    pub(crate) closed: bool,
}

impl ProcClient {
    /// Connects to `path`, sends `Hello{version: 1, features: 0}`, and
    /// validates the echoed handshake fields (LP-18).
    ///
    /// # Errors
    ///
    /// Socket I/O failure, a missing or invalid handshake echo, a daemon
    /// `Error` reply, or a handshake timeout.
    pub fn connect(path: &Path) -> Result<Self, ClientError> {
        let transport = Transport::connect(path)?;
        let mut client = Self {
            transport,
            events: VecDeque::new(),
            closed: false,
        };
        let request = Request::Hello {
            version: PROTOCOL_VERSION,
            features: 0,
        };
        let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
        match client.send_and_read(&request, deadline) {
            Ok(Reply::Hello { version, features }) => {
                validate_hello(version, features).map_err(|_| ClientError::Handshake)?;
                Ok(client)
            }
            Ok(_) | Err(ClientError::Daemon { .. }) | Err(ClientError::Protocol(_)) => {
                Err(ClientError::Handshake)
            }
            Err(ClientError::UnexpectedReply)
            | Err(ClientError::Timeout)
            | Err(ClientError::Closed) => Err(ClientError::Handshake),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn encode(request: &Request) -> Result<Vec<u8>, ClientError> {
        let mut wire = Vec::new();
        encode_request(request, &mut wire).map_err(ClientError::Protocol)?;
        Ok(wire)
    }

    pub(crate) fn send_bytes(
        &mut self,
        request: &Request,
        deadline: Instant,
    ) -> Result<(), ClientError> {
        if self.closed {
            return Err(ClientError::Closed);
        }
        let wire = Self::encode(request)?;
        if let Err(error) = self.transport.write_all(&wire, deadline) {
            if matches!(error, ClientError::Closed) {
                self.closed = true;
            }
            return Err(error);
        }
        Ok(())
    }

    pub(crate) fn send_request(&mut self, request: &Request) -> Result<(), ClientError> {
        self.send_bytes(request, Instant::now() + REQUEST_TIMEOUT)
    }

    pub(crate) fn send_and_read(
        &mut self,
        request: &Request,
        deadline: Instant,
    ) -> Result<Reply, ClientError> {
        self.send_bytes(request, deadline)?;
        self.read_reply(deadline)
    }

    /// Reads until one non-stream reply arrives, queuing stream events in the
    /// bounded event buffer.
    pub(crate) fn read_reply(&mut self, deadline: Instant) -> Result<Reply, ClientError> {
        match self.read_reply_including_error(deadline)? {
            Reply::Error { code, msg } => Err(ClientError::Daemon { code, msg }),
            other => Ok(other),
        }
    }

    /// Reads until one non-stream reply arrives, returning daemon `Error`
    /// frames instead of mapping them.
    pub(crate) fn read_reply_including_error(
        &mut self,
        deadline: Instant,
    ) -> Result<Reply, ClientError> {
        loop {
            let reply = match self.transport.read_frame(Some(deadline)) {
                Ok(Some(reply)) => reply,
                Ok(None) => return Err(ClientError::Timeout),
                Err(error) => {
                    if matches!(error, ClientError::Closed | ClientError::Protocol(_)) {
                        self.closed = true;
                    }
                    return Err(error);
                }
            };
            match reply {
                Reply::Entry { .. } | Reply::Gap { .. } => self.push_event(reply)?,
                other => return Ok(other),
            }
        }
    }

    pub(crate) fn send_raw(&mut self, wire: &[u8]) -> Result<(), ClientError> {
        if self.closed {
            return Err(ClientError::Closed);
        }
        if let Err(error) = self
            .transport
            .write_all(wire, Instant::now() + REQUEST_TIMEOUT)
        {
            if matches!(error, ClientError::Closed) {
                self.closed = true;
            }
            return Err(error);
        }
        Ok(())
    }

    pub(crate) fn push_event(&mut self, reply: Reply) -> Result<(), ClientError> {
        if self.events.len() >= EVENT_BUFFER_LEN {
            self.closed = true;
            return Err(ClientError::EventBufferFull);
        }
        self.events.push_back(reply);
        Ok(())
    }

    pub(crate) fn call(&mut self, request: &Request) -> Result<Reply, ClientError> {
        self.send_and_read(request, Instant::now() + REQUEST_TIMEOUT)
    }

    pub(crate) const fn is_closed(&self) -> bool {
        self.closed
    }

    pub(crate) fn events_len(&self) -> usize {
        self.events.len()
    }

    pub(crate) fn pop_event(&mut self) -> Option<Reply> {
        self.events.pop_front()
    }

    pub(crate) fn events_push_front(&mut self, reply: Reply) {
        self.events.push_front(reply);
    }

    pub(crate) fn read_nonblocking(&mut self) -> Result<Option<Reply>, ClientError> {
        if self.closed {
            return Err(ClientError::Closed);
        }
        match self.transport.read_frame(None) {
            Ok(reply) => Ok(reply),
            Err(error) => {
                if matches!(error, ClientError::Closed | ClientError::Protocol(_)) {
                    self.closed = true;
                }
                Err(error)
            }
        }
    }

    /// Reads one complete reply without blocking, or `None` when none is
    /// immediately available. Used by the asynchronous input writer.
    ///
    /// # Errors
    ///
    /// Transport, malformed frame, or closed connection.
    pub fn poll_reply(&mut self) -> Result<Option<Reply>, ClientError> {
        self.read_nonblocking()
    }

    /// Waits up to `timeout` for socket readability.
    ///
    /// # Errors
    ///
    /// Transport or poll failure.
    pub fn wait_readable(&mut self, timeout: Duration) -> Result<bool, ClientError> {
        self.transport.wait_readable(timeout)
    }

    /// Blocks until the next streamed `Entry`, `Gap`, or `Error` reply.
    ///
    /// # Errors
    ///
    /// Transport, malformed frame, or unexpected non-stream reply.
    pub fn next_event_blocking(&mut self) -> Result<Reply, ClientError> {
        if let Some(event) = self.pop_event() {
            return Ok(event);
        }
        if self.closed {
            return Err(ClientError::Closed);
        }
        match self.transport.read_frame_wait() {
            Ok(reply @ (Reply::Entry { .. } | Reply::Gap { .. } | Reply::Error { .. })) => {
                Ok(reply)
            }
            Ok(_) => Err(ClientError::UnexpectedReply),
            Err(error) => {
                if matches!(error, ClientError::Closed | ClientError::Protocol(_)) {
                    self.closed = true;
                }
                Err(error)
            }
        }
    }

    pub(crate) fn read_wait_reply(&mut self) -> Result<Reply, ClientError> {
        loop {
            if self.closed {
                return Err(ClientError::Closed);
            }
            let reply = match self.transport.read_frame_wait() {
                Ok(reply) => reply,
                Err(error) => {
                    if matches!(error, ClientError::Closed | ClientError::Protocol(_)) {
                        self.closed = true;
                    }
                    return Err(error);
                }
            };
            match reply {
                Reply::Entry { .. } | Reply::Gap { .. } => self.push_event(reply)?,
                Reply::Error { code, msg } => return Err(ClientError::Daemon { code, msg }),
                other => return Ok(other),
            }
        }
    }
}
