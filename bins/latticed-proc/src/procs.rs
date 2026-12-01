//! PTY masters and child exits: reads into journals, writes input, reaps.

use lattice_proc_ipc::{EntryKind, ExitStatus, ProcId};
use lattice_proc_state::{Entry, Status};
use rustix::event::PollFlags;
use rustix::process::{Pid, WaitOptions};

use crate::server::{READ_CHUNK, Server};

/// Most chunks drained from a PTY when its child is reaped (4 MiB).
const DRAIN_ROUNDS: usize = 64;

/// A region entry as a wire entry.
pub(crate) fn to_wire(entry: &Entry) -> EntryKind {
    match entry {
        Entry::Out { proc, bytes } => EntryKind::Out {
            proc: ProcId::from_raw(*proc),
            bytes: bytes.clone(),
        },
        Entry::Exit { proc, status } => EntryKind::Exit {
            proc: ProcId::from_raw(*proc),
            status: status_to_wire(*status),
        },
    }
}

/// A region exit status as a wire one.
pub(crate) fn status_to_wire(status: Status) -> ExitStatus {
    match status {
        Status::Code(c) => ExitStatus::Code(c),
        Status::Signal(s) => ExitStatus::Signal(s),
    }
}

impl Server {
    pub(crate) fn on_master(&mut self, id: u64, ev: PollFlags) {
        if ev.contains(PollFlags::OUT) {
            self.write_input(id);
        }
        if ev.intersects(PollFlags::IN | PollFlags::HUP | PollFlags::ERR) {
            self.read_master(id, 1);
        }
    }

    /// Reads up to `rounds` chunks from a PTY into its journal. Closes the master on EOF.
    fn read_master(&mut self, id: u64, rounds: usize) {
        let Some(p) = self.live.get_mut(&id) else {
            return;
        };
        let mut buf = vec![0; READ_CHUNK];
        for _ in 0..rounds {
            let Some(master) = &p.master else { return };
            let n = match rustix::io::read(master, &mut buf) {
                Ok(0) => 0,
                Ok(n) => n,
                Err(rustix::io::Errno::AGAIN | rustix::io::Errno::INTR) => return,
                // EIO: every slave fd closed (Linux); the child is gone or going.
                Err(_) => 0,
            };
            let Some(s) = self.journals.get_mut(&p.journal) else {
                return;
            };
            if n == 0 {
                p.master = None;
                let record = s.state.procs().into_iter().find(|r| r.id() == id);
                if let Some(r) = record {
                    s.state.update_proc(&r.without_master());
                }
                return;
            }
            let bytes = buf[..n].to_vec();
            s.state.append(&Entry::Out { proc: id, bytes });
        }
    }

    /// Writes pending input to a PTY without blocking.
    pub(crate) fn write_input(&mut self, id: u64) {
        let Some(p) = self.live.get_mut(&id) else {
            return;
        };
        let Some(master) = &p.master else {
            return p.input.clear();
        };
        while !p.input.is_empty() {
            match rustix::io::write(master, &p.input) {
                Ok(n) => drop(p.input.drain(..n)),
                Err(rustix::io::Errno::AGAIN | rustix::io::Errno::INTR) => break,
                Err(_) => return p.input.clear(),
            }
        }
    }

    /// Reaps every exited child: drains its PTY, then appends `Exit` to its journal.
    ///
    /// `wait` (pid -1), not `waitpid(None)` (pid 0): children run in their own sessions.
    pub(crate) fn reap(&mut self) {
        while let Ok(Some((pid, status))) = rustix::process::wait(WaitOptions::NOHANG) {
            let status = match (status.exit_status(), status.terminating_signal()) {
                (Some(code), _) => Status::Code(code),
                (None, Some(sig)) => Status::Signal(sig),
                (None, None) => continue,
            };
            let pid = pid_u32(pid);
            let found = self.live.iter().find(|(_, p)| p.pid == pid);
            let Some(id) = found.map(|(id, _)| *id) else {
                continue;
            };
            self.read_master(id, DRAIN_ROUNDS);
            let Some(p) = self.live.remove(&id) else {
                continue;
            };
            let Some(s) = self.journals.get_mut(&p.journal) else {
                continue;
            };
            if let Some(r) = s.state.procs().into_iter().find(|r| r.id() == id) {
                s.state.update_proc(&r.exited(status));
            }
            s.state.append(&Entry::Exit { proc: id, status });
        }
    }
}

fn pid_u32(pid: Pid) -> u32 {
    u32::try_from(pid.as_raw_nonzero().get()).unwrap_or(0)
}
