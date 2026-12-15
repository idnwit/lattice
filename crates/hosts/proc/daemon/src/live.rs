use crate::error::{MSG_NO_SUCH_PROC, MSG_SPAWN, error_reply, state_reply};
use crate::limits::{DRAIN_ROUNDS, PTY_READ_ROUNDS};
use lattice_proc_ipc::{ErrorCode, ExitStatus, JournalId, ProcRef, Reply, Size, SpawnSpec};
use lattice_proc_state::PROC_OUTPUT_CHUNK_MAX_BYTES;
use lattice_proc_sys::{ChildStatus, PollFlags, PtyRead, SpawnRequest, read_master, resize, spawn};
use std::io;
use std::os::fd::OwnedFd;

use crate::input::PendingInput;

/// Identity of one live recorded process in the daemon's fd table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct LiveKey {
    pub(crate) journal: JournalId,
    pub(crate) proc_ref: ProcRef,
}

/// One spawned process and its PTY master while it lives.
#[derive(Debug)]
pub(crate) struct Live {
    pub(crate) pid: u32,
    pub(crate) master: Option<OwnedFd>,
    pub(crate) pending_input: Option<PendingInput>,
}

impl Live {
    fn new(pid: u32, master: OwnedFd) -> Self {
        Self {
            pid,
            master: Some(master),
            pending_input: None,
        }
    }
}

impl crate::server::Server {
    /// Validates LP-31, spawns through the PTY boundary, and records the
    /// process (LP-30, LP-32).
    pub(crate) fn spawn_process(&mut self, spec: SpawnSpec) -> Reply {
        if let Err(error) = self.core.validate_spawn(&spec) {
            return state_reply(error);
        }
        let cwd = (!spec.cwd().is_empty()).then(|| spec.cwd().to_owned());
        let request = SpawnRequest::new(
            spec.argv().to_vec(),
            spec.env().to_vec(),
            cwd,
            spec.cols(),
            spec.rows(),
        );
        let child = match spawn(&request) {
            Ok(child) => child,
            Err(error) => {
                tracing::warn!(error = %error, "spawn failed");
                return error_reply(ErrorCode::SpawnFailed, MSG_SPAWN);
            }
        };
        let (pid, master) = child.into_parts();
        match self.core.spawn(&spec, pid) {
            Ok(info) => {
                let key = LiveKey {
                    journal: spec.journal(),
                    proc_ref: info.proc_ref(),
                };
                self.children.insert(key, Live::new(pid, master));
                self.sessions.entry(spec.journal()).or_default().insert(pid);
                Reply::Spawned {
                    journal: spec.journal(),
                    proc: info.proc(),
                    epoch: info.epoch(),
                    pid: info.pid(),
                    template: info.template().clone(),
                }
            }
            Err(error) => {
                if let Err(signal_error) = lattice_proc_sys::signal_process(pid, 9) {
                    tracing::debug!(error = %signal_error, "spawn cleanup signal failed");
                }
                state_reply(error)
            }
        }
    }

    /// Handles PTY master readiness for `key`.
    pub(crate) fn on_master_event(&mut self, key: LiveKey, revents: PollFlags) {
        if revents.contains(PollFlags::OUT) {
            self.write_pending_input(key);
        }
        if revents.intersects(PollFlags::IN | PollFlags::HUP | PollFlags::ERR) {
            self.read_master_into_journal(key);
        }
    }

    /// Reads available PTY output into one output record per chunk of at most
    /// `PROC_OUTPUT_CHUNK_MAX_BYTES` bytes (LP-36).
    fn read_master_into_journal(&mut self, key: LiveKey) {
        let mut chunks = Vec::new();
        let mut close = false;
        let mut pending_reply: Option<(Option<usize>, Reply)> = None;
        {
            let Some(live) = self.children.get_mut(&key) else {
                return;
            };
            let Some(master) = live.master.as_ref() else {
                return;
            };
            let mut buf = vec![0_u8; PROC_OUTPUT_CHUNK_MAX_BYTES];
            for _ in 0..PTY_READ_ROUNDS {
                match read_master(master, &mut buf) {
                    Ok(PtyRead::Data(n)) if n > 0 => {
                        let Some(bytes) = buf.get(..n) else {
                            break;
                        };
                        chunks.push(bytes.to_vec());
                    }
                    Ok(PtyRead::Data(_)) | Ok(PtyRead::Eof) => {
                        close = true;
                        break;
                    }
                    Ok(PtyRead::WouldBlock) => break,
                    Err(error) => {
                        tracing::debug!(error = %error, "pty read failed");
                        close = true;
                        break;
                    }
                }
            }
            if close {
                live.master = None;
                if let Some(pending) = live.pending_input.take() {
                    pending_reply = Some((
                        pending.waiter,
                        error_reply(ErrorCode::NoSuchProc, MSG_NO_SUCH_PROC),
                    ));
                }
            }
        }
        for bytes in chunks {
            if let Err(error) = self.core.append_output(&key.journal, key.proc_ref, bytes) {
                tracing::warn!(code = error.code(), "output append failed");
                break;
            }
        }
        if let Some((Some(client), reply)) = pending_reply {
            self.queue_reply(client, reply);
        }
    }

    /// Drains remaining output from an exiting child's master (LP-36).
    fn drain_master(&mut self, journal: JournalId, proc_ref: ProcRef, master: &OwnedFd) {
        let mut buf = vec![0_u8; PROC_OUTPUT_CHUNK_MAX_BYTES];
        for _ in 0..DRAIN_ROUNDS {
            match read_master(master, &mut buf) {
                Ok(PtyRead::Data(n)) if n > 0 => {
                    let Some(bytes) = buf.get(..n) else {
                        break;
                    };
                    if let Err(error) = self.core.append_output(&journal, proc_ref, bytes.to_vec())
                    {
                        tracing::warn!(code = error.code(), "drain append failed");
                        break;
                    }
                }
                Ok(PtyRead::Data(_)) | Ok(PtyRead::Eof) | Ok(PtyRead::WouldBlock) => break,
                Err(error) => {
                    tracing::debug!(error = %error, "drain read failed");
                    break;
                }
            }
        }
    }

    /// Resizes a live process PTY and journals one resize record (LP-34).
    pub(crate) fn resize(
        &mut self,
        journal: JournalId,
        proc_ref: ProcRef,
        size: Size,
    ) -> Option<Reply> {
        if let Err(error) = self.core.live_process(&journal, proc_ref) {
            return Some(state_reply(error));
        }
        let key = LiveKey { journal, proc_ref };
        let resized = match self
            .children
            .get(&key)
            .and_then(|live| live.master.as_ref())
        {
            Some(master) => resize(master, size.cols(), size.rows()),
            None => return Some(error_reply(ErrorCode::NoSuchProc, MSG_NO_SUCH_PROC)),
        };
        if let Err(error) = resized {
            tracing::debug!(error = %error, "pty resize failed");
            return Some(error_reply(ErrorCode::Malformed, "proc.size"));
        }
        match self.core.resize(&journal, proc_ref, size) {
            Ok(_) => None,
            Err(error) => Some(state_reply(error)),
        }
    }

    /// Sends `signo` to one live process (LP-34).
    pub(crate) fn signal(
        &mut self,
        journal: JournalId,
        proc_ref: ProcRef,
        signo: i32,
    ) -> Option<Reply> {
        if let Err(error) = self.core.live_process(&journal, proc_ref) {
            return Some(state_reply(error));
        }
        let key = LiveKey { journal, proc_ref };
        let Some(pid) = self.children.get(&key).map(|live| live.pid) else {
            return Some(error_reply(ErrorCode::NoSuchProc, MSG_NO_SUCH_PROC));
        };
        match lattice_proc_sys::signal_process(pid, signo) {
            Ok(()) => None,
            Err(error) => {
                tracing::debug!(error = %error, "signal failed");
                Some(error_reply(ErrorCode::NoSuchProc, MSG_NO_SUCH_PROC))
            }
        }
    }

    /// Reaps one child, drains remaining PTY output, and appends its exit
    /// record (LP-36).
    pub(crate) fn on_child_exit(&mut self, pid: u32, status: ChildStatus) {
        let Some(key) = self
            .children
            .iter()
            .find(|(_, live)| live.pid == pid)
            .map(|(key, _)| *key)
        else {
            return;
        };
        let Some(mut live) = self.children.remove(&key) else {
            return;
        };
        if let Some(master) = live.master.take() {
            self.drain_master(key.journal, key.proc_ref, &master);
        }
        if let Some(pending) = live.pending_input.take()
            && let Some(client) = pending.waiter
        {
            self.queue_reply(client, error_reply(ErrorCode::NoSuchProc, MSG_NO_SUCH_PROC));
        }
        let exit = match status {
            ChildStatus::Exited(code) => ExitStatus::Code(code),
            ChildStatus::Signaled(signal) => ExitStatus::Signal(signal),
        };
        if let Err(error) = self.core.append_exit(&key.journal, key.proc_ref, exit) {
            tracing::warn!(code = error.code(), "exit append failed");
        }
    }

    /// Reaps all ready children, reconciles adopted descendants, re-signals
    /// closing journals, and answers ready `Wait` requests (LP-37, LP-44).
    pub(crate) fn reap_and_maintain(&mut self) -> io::Result<()> {
        let mut reaped = false;
        loop {
            match lattice_proc_sys::reap_any_nonblocking() {
                Ok(Some((pid, status))) => {
                    reaped = true;
                    self.on_child_exit(pid, status);
                }
                Ok(None) => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
        if reaped {
            self.reconcile_descendants();
            self.resignal_closing();
        }
        self.flush_ready_waits();
        Ok(())
    }
}
