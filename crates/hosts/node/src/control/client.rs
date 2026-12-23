//! The command side of the control socket.

use super::ControlError;
use super::socket::SocketDir;
use std::io::{BufRead as _, BufReader, ErrorKind, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

/// Longest wait for the node to take a request.
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// Longest answer line: `ok` and a payload.
const MAX_ANSWER_BYTES: u64 = lattice_pairing::MAX_PAIR_PAYLOAD_BYTES as u64 + 64;

/// One connection to a running node.
#[derive(Debug)]
pub struct ControlClient {
    stream: BufReader<UnixStream>,
}

impl ControlClient {
    /// Connects to the node running `data_dir`; `None` when no socket there
    /// answers.
    ///
    /// # Errors
    ///
    /// The socket exists but cannot be used.
    pub fn connect(data_dir: &Path) -> Result<Option<Self>, ControlError> {
        let dir = match SocketDir::new(data_dir) {
            Ok(dir) => dir,
            // No node can listen on a path it cannot name.
            Err(ControlError::PathTooLong) => return Ok(None),
            Err(ControlError::Io(error)) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        match UnixStream::connect(dir.socket()) {
            Ok(stream) => Ok(Some(Self {
                stream: BufReader::new(stream),
            })),
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::NotFound | ErrorKind::ConnectionRefused
                ) =>
            {
                Ok(None)
            }
            Err(error) => Err(error.into()),
        }
    }

    /// Sends one request. The write side stays open, so a node can tell that
    /// this client went away.
    ///
    /// # Errors
    ///
    /// Socket I/O.
    pub fn send(&mut self, verb: &str, payload: &str) -> Result<(), ControlError> {
        let stream = self.stream.get_mut();
        stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
        let length = payload.len();
        stream.write_all(format!("{verb} {length}\n{payload}").as_bytes())?;
        Ok(())
    }

    /// The next answer line, within `timeout`.
    ///
    /// # Errors
    ///
    /// Socket I/O, or the node closed without a whole line.
    pub fn line(&mut self, timeout: Duration) -> Result<String, ControlError> {
        self.stream.get_ref().set_read_timeout(Some(timeout))?;
        let mut line = String::new();
        (&mut self.stream)
            .take(MAX_ANSWER_BYTES)
            .read_line(&mut line)?;
        match line.strip_suffix('\n') {
            Some(line) => Ok(line.to_owned()),
            None => Err(std::io::Error::from(ErrorKind::UnexpectedEof).into()),
        }
    }
}
