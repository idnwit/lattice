//! Nonblocking streamed-event polling for subscriptions.

use lattice_proc_ipc::Reply;

use crate::client::{EVENT_BUFFER_LEN, ProcClient};
use crate::error::ClientError;

impl ProcClient {
    /// Drains up to `max` streamed `Entry` or `Gap` replies without blocking.
    ///
    /// A full bounded queue pauses reading: bytes stay in the socket until
    /// the next poll. A daemon `Error` reply returns [`ClientError::Daemon`].
    ///
    /// # Errors
    ///
    /// Transport failure, malformed frame, daemon error, or unexpected
    /// non-stream reply.
    pub fn poll_events(&mut self, max: usize) -> Result<Vec<Reply>, ClientError> {
        let mut out = Vec::new();
        if max == 0 {
            return Ok(out);
        }
        loop {
            self.drain_events(max, &mut out);
            if out.len() >= max || self.events_len() >= EVENT_BUFFER_LEN {
                break;
            }
            if self.is_closed() {
                if out.is_empty() {
                    return Err(ClientError::Closed);
                }
                break;
            }
            match self.pull_event() {
                Ok(true) => {}
                Ok(false) => break,
                Err(error) => {
                    self.restore_events(out);
                    return Err(error);
                }
            }
        }
        Ok(out)
    }

    fn pull_event(&mut self) -> Result<bool, ClientError> {
        let Some(reply) = self.read_nonblocking()? else {
            return Ok(false);
        };
        match reply {
            Reply::Entry { .. } | Reply::Gap { .. } => {
                self.push_event(reply)?;
                Ok(true)
            }
            Reply::Error { code, msg } => Err(ClientError::Daemon { code, msg }),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    fn drain_events(&mut self, max: usize, out: &mut Vec<Reply>) {
        while out.len() < max {
            let Some(reply) = self.pop_event() else {
                break;
            };
            out.push(reply);
        }
    }

    fn restore_events(&mut self, mut out: Vec<Reply>) {
        while let Some(reply) = out.pop() {
            self.events_push_front(reply);
        }
    }
}
