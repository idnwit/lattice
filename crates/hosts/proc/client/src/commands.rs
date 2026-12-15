//! Typed request helpers for every v1 daemon operation.

use lattice_proc_ipc::{
    CloseMode, Epoch, JournalId, Offset, ProcId, Reply, Request, Seq, Size, SpawnSpec, TemplateName,
};

use crate::client::{ProcClient, REQUEST_TIMEOUT};
use crate::error::ClientError;
use std::time::Instant;

/// Result of `Open` (LP-23).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    /// Created journal.
    pub journal: JournalId,
    /// Oldest kept record offset.
    pub start_off: Offset,
    /// Exclusive end offset.
    pub end_off: Offset,
    /// Oldest kept sequence.
    pub start_seq: Seq,
    /// Next sequence to assign.
    pub next_seq: Seq,
}

/// Validated `Spawned` echo (LP-31, PR-66).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spawned {
    /// Target journal.
    pub journal: JournalId,
    /// Created process id.
    pub proc: ProcId,
    /// Created process epoch.
    pub epoch: Epoch,
    /// OS pid.
    pub pid: u32,
    /// Template name echoed from the request.
    pub template: TemplateName,
}

impl ProcClient {
    /// Sends `Open` and validates the `Opened` echo.
    ///
    /// # Errors
    ///
    /// Transport, malformed reply, mismatched journal, or daemon error.
    pub fn open(
        &mut self,
        journal: JournalId,
        meta: &[u8],
        budget: u64,
    ) -> Result<Opened, ClientError> {
        let reply = self.call(&Request::Open {
            journal,
            meta: meta.to_vec(),
            budget,
        })?;
        match reply {
            Reply::Opened {
                journal: got,
                start_off,
                end_off,
                start_seq,
                next_seq,
            } if got == journal => Ok(Opened {
                journal: got,
                start_off,
                end_off,
                start_seq,
                next_seq,
            }),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Sends `Spawn` and validates the echoed journal, proc, epoch, template,
    /// and positive pid.
    ///
    /// # Errors
    ///
    /// Transport, malformed reply, mismatched echo, or daemon error.
    pub fn spawn(&mut self, spec: &SpawnSpec) -> Result<Spawned, ClientError> {
        let reply = self.call(&Request::Spawn(spec.clone()))?;
        let Reply::Spawned {
            journal,
            proc,
            epoch,
            pid,
            template,
        } = reply
        else {
            return Err(ClientError::UnexpectedReply);
        };
        if journal != spec.journal()
            || proc != spec.proc()
            || epoch != spec.epoch()
            || template.as_str() != spec.template()
            || pid == 0
        {
            return Err(ClientError::UnexpectedReply);
        }
        Ok(Spawned {
            journal,
            proc,
            epoch,
            pid,
            template,
        })
    }

    /// Sends `List` and returns journals in daemon order.
    ///
    /// # Errors
    ///
    /// Transport, malformed reply, or daemon error.
    pub fn list(&mut self) -> Result<Vec<lattice_proc_ipc::JournalInfo>, ClientError> {
        match self.call(&Request::List)? {
            Reply::Journals(list) => Ok(list),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Sends `Subscribe`; entries and gaps arrive through [`Self::poll_events`].
    ///
    /// # Errors
    ///
    /// Transport or encode failure.
    pub fn subscribe(&mut self, journal: JournalId, from_off: Offset) -> Result<(), ClientError> {
        self.send_request(&Request::Subscribe { journal, from_off })
    }

    /// Sends `Unsubscribe`; the daemon sends no reply on success.
    ///
    /// # Errors
    ///
    /// Transport or encode failure.
    pub fn unsubscribe(&mut self, journal: JournalId) -> Result<(), ClientError> {
        self.send_request(&Request::Unsubscribe { journal })
    }

    /// Sends `Trim` and validates the returned new `start_off`.
    ///
    /// # Errors
    ///
    /// Transport, malformed reply, mismatched journal, or daemon error.
    pub fn trim(&mut self, journal: JournalId, upto: Offset) -> Result<Offset, ClientError> {
        match self.call(&Request::Trim { journal, upto })? {
            Reply::Trimmed {
                journal: got,
                start_off,
            } if got == journal => Ok(start_off),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Sends `Input` without awaiting its `InputAck`; the caller polls
    /// [`ProcClient::poll_reply`] for the asynchronous acknowledgement.
    ///
    /// # Errors
    ///
    /// Transport or encode failure.
    pub fn input_send(
        &mut self,
        journal: JournalId,
        proc: ProcId,
        epoch: Epoch,
        bytes: &[u8],
    ) -> Result<(), ClientError> {
        let wire = ProcClient::encode(&Request::Input {
            journal,
            proc,
            epoch,
            bytes: bytes.to_vec(),
        })?;
        self.send_raw(&wire)
    }

    /// Sends an ordered no-reply request (`Resize` or `Signal`) followed by a
    /// `List` probe on the same connection; callers read the probe reply with
    /// [`ProcClient::poll_reply`] (PR-48, LP-34).
    ///
    /// # Errors
    ///
    /// Transport or encode failure.
    pub fn send_ordered(&mut self, request: &Request) -> Result<(), ClientError> {
        let mut wire = ProcClient::encode(request)?;
        wire.extend_from_slice(&ProcClient::encode(&Request::List)?);
        self.send_raw(&wire)
    }

    /// Sends `Input` and awaits the matching `InputAck` (LP-34, LP-35).
    ///
    /// # Errors
    ///
    /// Transport, malformed reply, mismatched echo, or daemon error.
    pub fn input(
        &mut self,
        journal: JournalId,
        proc: ProcId,
        epoch: Epoch,
        bytes: &[u8],
    ) -> Result<(), ClientError> {
        let reply = self.call(&Request::Input {
            journal,
            proc,
            epoch,
            bytes: bytes.to_vec(),
        })?;
        match reply {
            Reply::InputAck {
                journal: got_j,
                proc: got_p,
                epoch: got_e,
            } if got_j == journal && got_p == proc && got_e == epoch => Ok(()),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Sends `Resize`, whose success reply is absent, and probes with `List`
    /// to surface a preceding `Error` reply while keeping stream order.
    ///
    /// # Errors
    ///
    /// Transport, malformed reply, or daemon error.
    pub fn resize(
        &mut self,
        journal: JournalId,
        proc: ProcId,
        epoch: Epoch,
        size: Size,
    ) -> Result<(), ClientError> {
        let first = Request::Resize {
            journal,
            proc,
            epoch,
            size,
        };
        self.send_no_reply_probed(&first)
    }

    /// Sends `Signal`, whose success reply is absent, and probes with `List`.
    ///
    /// # Errors
    ///
    /// Transport, malformed reply, or daemon error.
    pub fn signal(
        &mut self,
        journal: JournalId,
        proc: ProcId,
        epoch: Epoch,
        signo: i32,
    ) -> Result<(), ClientError> {
        let first = Request::Signal {
            journal,
            proc,
            epoch,
            signo,
        };
        self.send_no_reply_probed(&first)
    }

    /// Sends `Drop` and validates the `Dropped` echo.
    ///
    /// # Errors
    ///
    /// Transport, malformed reply, mismatched journal, or daemon error.
    pub fn drop_journal(&mut self, journal: JournalId) -> Result<(), ClientError> {
        match self.call(&Request::Drop { journal })? {
            Reply::Dropped { journal: got } if got == journal => Ok(()),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Sends `Close` and validates the `Closed` echo.
    ///
    /// # Errors
    ///
    /// Transport, malformed reply, mismatched journal, or daemon error.
    pub fn close(&mut self, journal: JournalId, mode: CloseMode) -> Result<(), ClientError> {
        match self.call(&Request::Close { journal, mode })? {
            Reply::Closed { journal: got } if got == journal => Ok(()),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Sends `Wait` and awaits `Waited` (LP-45).
    ///
    /// # Errors
    ///
    /// Transport, malformed reply, mismatched journal, or daemon error.
    pub fn wait(&mut self, journal: JournalId) -> Result<(), ClientError> {
        match self.call(&Request::Wait { journal })? {
            Reply::Waited { journal: got } if got == journal => Ok(()),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Sends `Wait` and waits without a request timeout for `Waited` (LP-45).
    ///
    /// # Errors
    ///
    /// Transport, malformed reply, mismatched journal, or daemon error.
    pub fn wait_until_exit(&mut self, journal: JournalId) -> Result<(), ClientError> {
        let wire = ProcClient::encode(&Request::Wait { journal })?;
        self.send_raw(&wire)?;
        match self.read_wait_reply()? {
            Reply::Waited { journal: got } if got == journal => Ok(()),
            Reply::Error { code, msg } => Err(ClientError::Daemon { code, msg }),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    fn send_no_reply_probed(&mut self, request: &Request) -> Result<(), ClientError> {
        let mut wire = ProcClient::encode(request)?;
        let list = ProcClient::encode(&Request::List)?;
        wire.extend_from_slice(&list);
        self.send_raw(&wire)?;
        let deadline = Instant::now() + REQUEST_TIMEOUT;
        let mut error = None;
        loop {
            match self.read_reply_including_error(deadline)? {
                Reply::Journals(_) => break,
                Reply::Error { code, msg } => {
                    if error.is_none() {
                        error = Some(ClientError::Daemon { code, msg });
                    }
                }
                _ => return Err(ClientError::UnexpectedReply),
            }
        }
        match error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}
