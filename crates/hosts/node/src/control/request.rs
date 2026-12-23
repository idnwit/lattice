//! One request of the control socket: a line `<verb> <length>` and then exactly
//! that many bytes of payload.
//!
//! The length ends the request, so a client keeps its write side open while it
//! waits, and an end of stream then means that it went away.

use lattice_pairing::MAX_PAIR_PAYLOAD_BYTES;
use std::io::Read as _;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

/// The longest request line, its line feed included.
const MAX_LINE_BYTES: usize = 32;

/// What a client asks of the node.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Request {
    pub(super) verb: String,
    pub(super) payload: String,
}

/// Reads one request; `None` when it is malformed, too large, or not complete
/// within `timeout`.
pub(super) fn read(stream: &UnixStream, timeout: Duration) -> Option<Request> {
    let deadline = Instant::now() + timeout;
    let mut bytes = Vec::new();
    let line_end = loop {
        if let Some(end) = bytes.iter().position(|byte| *byte == b'\n') {
            break end;
        }
        if bytes.len() >= MAX_LINE_BYTES {
            return None;
        }
        fill(stream, deadline, &mut bytes)?;
    };
    let line = std::str::from_utf8(bytes.get(..line_end)?).ok()?;
    let (verb, length) = line.rsplit_once(' ')?;
    let length: usize = length.parse().ok()?;
    if length > MAX_PAIR_PAYLOAD_BYTES {
        return None;
    }
    let verb = verb.to_owned();
    let start = line_end + 1;
    while bytes.len() - start < length {
        fill(stream, deadline, &mut bytes)?;
    }
    let payload = bytes.get(start..)?;
    if payload.len() != length {
        return None;
    }
    let payload = String::from_utf8(payload.to_vec()).ok()?;
    Some(Request { verb, payload })
}

/// Appends what the client sent next; `None` at its end of stream or at the
/// deadline.
fn fill(mut stream: &UnixStream, deadline: Instant, bytes: &mut Vec<u8>) -> Option<()> {
    let left = deadline.checked_duration_since(Instant::now())?;
    stream.set_read_timeout(Some(left)).ok()?;
    let mut chunk = [0_u8; 1024];
    let read = stream.read(&mut chunk).ok().filter(|read| *read > 0)?;
    bytes.extend_from_slice(chunk.get(..read)?);
    Some(())
}
