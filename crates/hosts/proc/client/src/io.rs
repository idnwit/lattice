//! Nonblocking Unix-socket transport with poll-based deadlines and framing.

use std::io::{self, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use lattice_proc_ipc::{Reply, decode_reply};
use lattice_proc_wire::FrameDecoder;
use rustix::event::{PollFd, PollFlags, Timespec};

use crate::error::ClientError;

/// Bytes read from the socket per syscall.
const READ_CHUNK: usize = 8192;

/// Transport over one nonblocking Unix stream with an incremental decoder.
pub(crate) struct Transport {
    stream: UnixStream,
    decoder: FrameDecoder,
}

impl Transport {
    pub(crate) fn connect(path: &Path) -> Result<Self, ClientError> {
        let stream =
            UnixStream::connect(path).map_err(|error| ClientError::io("connect", error))?;
        stream
            .set_nonblocking(true)
            .map_err(|error| ClientError::io("nonblocking", error))?;
        Ok(Self {
            stream,
            decoder: FrameDecoder::new(),
        })
    }

    pub(crate) fn write_all(&mut self, bytes: &[u8], deadline: Instant) -> Result<(), ClientError> {
        let mut offset = 0;
        while offset < bytes.len() {
            let Some(rest) = bytes.get(offset..) else {
                return Ok(());
            };
            match (&self.stream).write(rest) {
                Ok(0) => return Err(ClientError::Closed),
                Ok(written) => offset = offset.saturating_add(written),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    self.wait_deadline(PollFlags::OUT, deadline)?;
                }
                Err(error) => return Err(ClientError::io("write", error)),
            }
        }
        Ok(())
    }

    /// Reads one complete frame. `deadline` `Some` waits for bytes until the
    /// deadline; `None` returns `Ok(None)` when no complete frame is ready.
    pub(crate) fn read_frame(
        &mut self,
        deadline: Option<Instant>,
    ) -> Result<Option<Reply>, ClientError> {
        loop {
            if let Some(reply) = self.next_decoded()? {
                return Ok(Some(reply));
            }
            if !self.read_into_buffer(deadline)? {
                return Ok(None);
            }
        }
    }

    /// Reads one complete frame, waiting indefinitely for socket input.
    pub(crate) fn read_frame_wait(&mut self) -> Result<Reply, ClientError> {
        loop {
            if let Some(reply) = self.next_decoded()? {
                return Ok(reply);
            }
            self.wait_blocking(PollFlags::IN)?;
            self.read_chunk()?;
        }
    }

    /// Waits up to `timeout` for readability; `false` on timeout.
    pub(crate) fn wait_readable(&mut self, timeout: Duration) -> Result<bool, ClientError> {
        let timespec = timespec_of(timeout);
        let ready = self.poll_once(PollFlags::IN, Some(&timespec))?;
        Ok(ready > 0)
    }

    fn next_decoded(&mut self) -> Result<Option<Reply>, ClientError> {
        match self.decoder.next_frame() {
            Ok(Some(frame)) => {
                let reply = decode_reply(&frame)
                    .map_err(ClientError::Protocol)?
                    .ok_or(ClientError::UnexpectedReply)?;
                Ok(Some(reply))
            }
            Ok(None) => Ok(None),
            Err(error) => Err(ClientError::Protocol(error)),
        }
    }

    /// Returns `true` when bytes were read, `false` only when nonblocking
    /// `deadline` is `None` and no bytes were ready.
    fn read_into_buffer(&mut self, deadline: Option<Instant>) -> Result<bool, ClientError> {
        let mut buf = [0_u8; READ_CHUNK];
        loop {
            match (&self.stream).read(&mut buf) {
                Ok(0) => return Err(ClientError::Closed),
                Ok(n) => {
                    self.decoder.push(buf.get(..n).unwrap_or(&[]));
                    return Ok(true);
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => match deadline {
                    Some(deadline) => self.wait_deadline(PollFlags::IN, deadline)?,
                    None => return Ok(false),
                },
                Err(error) => return Err(ClientError::io("read", error)),
            }
        }
    }

    fn read_chunk(&mut self) -> Result<(), ClientError> {
        let mut buf = [0_u8; READ_CHUNK];
        loop {
            match (&self.stream).read(&mut buf) {
                Ok(0) => return Err(ClientError::Closed),
                Ok(n) => {
                    self.decoder.push(buf.get(..n).unwrap_or(&[]));
                    return Ok(());
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    self.wait_blocking(PollFlags::IN)?;
                }
                Err(error) => return Err(ClientError::io("read", error)),
            }
        }
    }

    fn wait_deadline(&self, flags: PollFlags, deadline: Instant) -> Result<(), ClientError> {
        let now = Instant::now();
        if now >= deadline {
            return Err(ClientError::Timeout);
        }
        let timespec = timespec_of(deadline.duration_since(now));
        if self.poll_once(flags, Some(&timespec))? == 0 {
            return Err(ClientError::Timeout);
        }
        Ok(())
    }

    fn wait_blocking(&self, flags: PollFlags) -> Result<(), ClientError> {
        loop {
            if self.poll_once(flags, None)? > 0 {
                return Ok(());
            }
        }
    }

    fn poll_once(
        &self,
        flags: PollFlags,
        timespec: Option<&Timespec>,
    ) -> Result<usize, ClientError> {
        loop {
            let mut fds = [PollFd::new(&self.stream, flags)];
            match rustix::event::poll(&mut fds, timespec) {
                Ok(ready) => {
                    let revents = fds
                        .first()
                        .map(PollFd::revents)
                        .unwrap_or(PollFlags::empty());
                    if revents.intersects(PollFlags::ERR | PollFlags::NVAL) {
                        return Err(ClientError::Closed);
                    }
                    return Ok(ready);
                }
                Err(rustix::io::Errno::INTR) => {}
                Err(error) => return Err(ClientError::io("poll", error.into())),
            }
        }
    }
}

fn timespec_of(duration: Duration) -> Timespec {
    Timespec {
        tv_sec: i64::try_from(duration.as_secs()).unwrap_or(i64::MAX),
        tv_nsec: duration.subsec_nanos().into(),
    }
}
