//! Per-process ordered input writer state and daemon connection handling
//! (PR-45, PR-46, PR-48, LP-35).

use std::collections::VecDeque;
use std::path::Path;
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant};

use lattice_proc_client::{ClientError, ProcClient};
use lattice_proc_ipc::{JournalId, ProcRef as IpcProcRef, Reply, Request, Size as IpcSize};
use tokio::sync::watch;

use crate::input_writer::{InputProgress, WriterCommand, publish, release};

/// Longest wait for one ordered `Resize`/`Signal` probe reply.
const ORDERED_TIMEOUT: Duration = Duration::from_secs(30);

fn resize_request(journal: JournalId, proc_ref: IpcProcRef, size: IpcSize) -> Request {
    Request::Resize {
        journal,
        proc: proc_ref.proc(),
        epoch: proc_ref.epoch(),
        size,
    }
}

fn signal_request(journal: JournalId, proc_ref: IpcProcRef, signo: i32) -> Request {
    Request::Signal {
        journal,
        proc: proc_ref.proc(),
        epoch: proc_ref.epoch(),
        signo,
    }
}

struct Flight {
    proc_ref: IpcProcRef,
    len: u64,
}

struct Probe {
    done: SyncSender<Result<(), ClientError>>,
    error: Option<ClientError>,
    deadline: Instant,
}

/// One process's ordered connection, queued effects, and in-flight state.
pub(crate) struct ProcWriter {
    raw: u64,
    client: ProcClient,
    queue: VecDeque<WriterCommand>,
    in_flight: Option<Flight>,
    probe: Option<Probe>,
}

impl ProcWriter {
    pub(crate) fn connect(path: &Path, raw: u64) -> Result<Self, ClientError> {
        Ok(Self {
            raw,
            client: ProcClient::connect(path)?,
            queue: VecDeque::new(),
            in_flight: None,
            probe: None,
        })
    }

    pub(crate) fn push(&mut self, command: WriterCommand) {
        self.queue.push_back(command);
    }

    pub(crate) fn has_pending(&self) -> bool {
        self.probe.is_some() || self.in_flight.is_some() || !self.queue.is_empty()
    }

    /// Advances this process by one nonblocking poll/send slice; returns
    /// `false` when the connection or process must be dropped.
    pub(crate) fn step(
        &mut self,
        journal: JournalId,
        progress: &mut InputProgress,
        tx: &watch::Sender<InputProgress>,
    ) -> bool {
        if self.probe.is_some() {
            return self.poll_probe(progress, tx);
        }
        if !self.poll_flight(progress, tx) {
            return false;
        }
        self.send_ready(journal, progress, tx);
        true
    }

    fn poll_probe(
        &mut self,
        progress: &mut InputProgress,
        tx: &watch::Sender<InputProgress>,
    ) -> bool {
        loop {
            match self.client.poll_reply() {
                Ok(Some(reply)) => {
                    if let Some(keep) = self.probe_reply(reply, progress, tx) {
                        return keep;
                    }
                }
                Ok(None) => {
                    let expired = self
                        .probe
                        .as_ref()
                        .is_some_and(|probe| Instant::now() >= probe.deadline);
                    if expired {
                        self.fail(progress, tx, Some(ClientError::Timeout));
                        return false;
                    }
                    return true;
                }
                Err(error) => {
                    self.fail(progress, tx, Some(error));
                    return false;
                }
            }
        }
    }

    /// Handles one reply while a probe is pending; `Some(false)` fails the
    /// process, `Some(true)` keeps waiting, `None` means the probe finished.
    fn probe_reply(
        &mut self,
        reply: Reply,
        progress: &mut InputProgress,
        tx: &watch::Sender<InputProgress>,
    ) -> Option<bool> {
        match reply {
            Reply::InputAck { proc, epoch, .. } => {
                if self.ack_matches(proc.raw(), epoch.raw()) {
                    self.ack(progress, tx);
                    None
                } else {
                    self.fail(progress, tx, Some(ClientError::UnexpectedReply));
                    Some(false)
                }
            }
            Reply::Error { code, msg } => {
                if let Some(probe) = self.probe.as_mut()
                    && probe.error.is_none()
                {
                    probe.error = Some(ClientError::Daemon { code, msg });
                }
                None
            }
            Reply::Journals(_) => {
                let Some(probe) = self.probe.take() else {
                    self.fail(progress, tx, Some(ClientError::UnexpectedReply));
                    return Some(false);
                };
                if let Some(error) = probe.error {
                    let _sent = probe.done.send(Err(error));
                    self.fail(progress, tx, None);
                    Some(false)
                } else {
                    let _sent = probe.done.send(Ok(()));
                    Some(true)
                }
            }
            _ => {
                self.fail(progress, tx, Some(ClientError::UnexpectedReply));
                Some(false)
            }
        }
    }

    fn poll_flight(
        &mut self,
        progress: &mut InputProgress,
        tx: &watch::Sender<InputProgress>,
    ) -> bool {
        loop {
            match self.client.poll_reply() {
                Ok(Some(reply)) => match reply {
                    Reply::InputAck { proc, epoch, .. }
                        if self.ack_matches(proc.raw(), epoch.raw()) =>
                    {
                        self.ack(progress, tx);
                    }
                    Reply::Error { code, msg } => {
                        self.fail(progress, tx, Some(ClientError::Daemon { code, msg }));
                        return false;
                    }
                    _ => {
                        self.fail(progress, tx, Some(ClientError::UnexpectedReply));
                        return false;
                    }
                },
                Ok(None) => return true,
                Err(error) => {
                    self.fail(progress, tx, Some(error));
                    return false;
                }
            }
        }
    }

    fn ack_matches(&self, proc: u64, epoch: u64) -> bool {
        self.in_flight.as_ref().is_some_and(|flight| {
            flight.proc_ref.proc().raw() == proc && flight.proc_ref.epoch().raw() == epoch
        })
    }

    fn ack(&mut self, progress: &mut InputProgress, tx: &watch::Sender<InputProgress>) {
        if let Some(flight) = self.in_flight.take() {
            release(progress, flight.proc_ref.proc().raw(), flight.len);
            publish(tx, progress);
        }
    }

    fn send_ready(
        &mut self,
        journal: JournalId,
        progress: &mut InputProgress,
        tx: &watch::Sender<InputProgress>,
    ) {
        loop {
            match self.queue.front() {
                Some(WriterCommand::Write { .. }) if self.in_flight.is_some() => return,
                Some(_) => {}
                None => return,
            }
            let Some(command) = self.queue.pop_front() else {
                return;
            };
            match command {
                WriterCommand::Write { proc_ref, bytes } => {
                    if !self.send_write(journal, proc_ref, &bytes, progress, tx) {
                        return;
                    }
                }
                WriterCommand::Resize {
                    proc_ref,
                    size,
                    done,
                } => {
                    self.begin_ordered(resize_request(journal, proc_ref, size), done, progress, tx);
                    return;
                }
                WriterCommand::Signal {
                    proc_ref,
                    signo,
                    done,
                } => {
                    self.begin_ordered(
                        signal_request(journal, proc_ref, signo),
                        done,
                        progress,
                        tx,
                    );
                    return;
                }
            }
        }
    }

    fn send_write(
        &mut self,
        journal: JournalId,
        proc_ref: IpcProcRef,
        bytes: &[u8],
        progress: &mut InputProgress,
        tx: &watch::Sender<InputProgress>,
    ) -> bool {
        let len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        match self
            .client
            .input_send(journal, proc_ref.proc(), proc_ref.epoch(), bytes)
        {
            Ok(()) => {
                self.in_flight = Some(Flight { proc_ref, len });
                true
            }
            Err(error) => {
                self.fail(progress, tx, Some(error));
                false
            }
        }
    }

    fn begin_ordered(
        &mut self,
        request: Request,
        done: SyncSender<Result<(), ClientError>>,
        progress: &mut InputProgress,
        tx: &watch::Sender<InputProgress>,
    ) {
        if let Err(error) = self.start_probe(request, done) {
            self.fail(progress, tx, Some(error));
        }
    }

    fn start_probe(
        &mut self,
        request: Request,
        done: SyncSender<Result<(), ClientError>>,
    ) -> Result<(), ClientError> {
        if let Err(error) = self.client.send_ordered(&request) {
            let _sent = done.send(Err(ClientError::Closed));
            return Err(error);
        }
        self.probe = Some(Probe {
            done,
            error: None,
            deadline: Instant::now() + ORDERED_TIMEOUT,
        });
        Ok(())
    }

    fn fail(
        &mut self,
        progress: &mut InputProgress,
        tx: &watch::Sender<InputProgress>,
        error: Option<ClientError>,
    ) {
        progress.failed.insert(self.raw);
        self.in_flight = None;
        if let Some(probe) = self.probe.take() {
            let _sent = probe.done.send(Err(error.unwrap_or(ClientError::Closed)));
        }
        while let Some(command) = self.queue.pop_front() {
            command.fail();
        }
        publish(tx, progress);
    }
}
