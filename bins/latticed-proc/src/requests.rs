//! Request dispatch (04-worker.md, Local IPC table).

use std::os::fd::AsRawFd;

use lattice_proc_ipc::{
    ErrorCode, FEATURE_UPGRADE, Frame, JournalId, JournalInfo, Offset, OpenSpec, PROTOCOL_VERSION,
    ProcId, ProcInfo, Reply, Request, SpawnSpec, decode_request,
};
use lattice_proc_state::{PROC_SLOTS, Proc, ProcState};
use rustix::process::{Pid, Signal};

use crate::fanout::{ClientIdx, Fanout};
use crate::procs::status_to_wire;
use crate::pty;
use crate::server::{INPUT_MAX, Live, Server, Slot};

/// What a request answers: a reply, or nothing (`Subscribe`, `Input`, ...).
pub(crate) type Answer = Option<Reply>;

pub(crate) fn error(code: ErrorCode, msg: &str) -> Answer {
    Some(Reply::Error {
        code,
        msg: msg.to_owned(),
    })
}

impl Server {
    /// Handles one frame from client `i`. Returns `false` when the client must be closed.
    pub(crate) fn handle(&mut self, i: ClientIdx, frame: &Frame) -> bool {
        let answer = match decode_request(frame) {
            Ok(Some(req)) => self.dispatch(i, req),
            Ok(None) => error(ErrorCode::Unsupported, "unknown message type"),
            Err(e) => {
                self.reply(i, error(ErrorCode::Malformed, e.code()));
                self.flush(i);
                return false;
            }
        };
        self.reply(i, answer);
        true
    }

    pub(crate) fn reply(&mut self, i: ClientIdx, answer: Answer) {
        if let (Some(reply), Some(Some(c))) = (answer, self.clients.get_mut(i)) {
            c.send(&reply);
        }
    }

    fn dispatch(&mut self, i: ClientIdx, req: Request) -> Answer {
        match req {
            Request::Hello { .. } => Some(Reply::Hello {
                version: PROTOCOL_VERSION,
                features: FEATURE_UPGRADE,
                proc_version: Some(crate::VERSION.to_owned()),
            }),
            Request::Open(spec) => self.open(spec),
            Request::Spawn(spec) => self.spawn(&spec),
            Request::List => Some(Reply::Journals(self.list())),
            Request::Subscribe { journal, from_off } => {
                let Some(s) = self.journals.get_mut(&journal) else {
                    return error(ErrorCode::NoSuchJournal, "subscribe");
                };
                s.fanout.subscribe(i, from_off.raw());
                None
            }
            Request::Unsubscribe { journal } => {
                if let Some(s) = self.journals.get_mut(&journal) {
                    s.fanout.unsubscribe(i);
                }
                None
            }
            Request::Trim { journal, upto } => match self.journals.get_mut(&journal) {
                Some(s) => Some(Reply::Trimmed {
                    start_off: Offset::from_raw(s.state.trim(upto.raw())),
                    journal,
                }),
                None => error(ErrorCode::NoSuchJournal, "trim"),
            },
            Request::Input { id, bytes } => self.input(id, &bytes),
            Request::Resize { id, cols, rows } => self.resize(id, cols, rows),
            Request::Signal { id, signo } => self.signal(id, signo),
            Request::Drop { journal } => self.drop_journal(journal),
            Request::Upgrade { path } => self.upgrade(i, &path),
        }
    }

    fn open(&mut self, spec: OpenSpec) -> Answer {
        let id = spec.journal().clone();
        if self.journals.contains_key(&id) {
            return error(ErrorCode::JournalExists, "open");
        }
        let state = match ProcState::create(id.as_bytes(), spec.meta(), spec.budget()) {
            Ok(state) => state,
            // v1 codes only (14-proc-state.md, rule 3): an out-of-range budget is malformed.
            Err(e @ lattice_proc_state::Error::Budget) => {
                return error(ErrorCode::Malformed, e.code());
            }
            Err(e) => return error(ErrorCode::Busy, &e.to_string()),
        };
        let fanout = Fanout::default();
        self.journals.insert(id.clone(), Slot { state, fanout });
        Some(Reply::Opened { journal: id })
    }

    fn spawn(&mut self, spec: &SpawnSpec) -> Answer {
        let Some(slot) = self.journals.get_mut(spec.journal()) else {
            return error(ErrorCode::NoSuchJournal, "spawn");
        };
        if slot.state.procs().len() >= usize::from(PROC_SLOTS) {
            return error(ErrorCode::SpawnFailed, "proc.slots");
        }
        let child = match pty::spawn(spec) {
            Ok(child) => child,
            Err(e) => return error(ErrorCode::SpawnFailed, &e.kind().to_string()),
        };
        let id = self.next_proc;
        self.next_proc = self.next_proc.saturating_add(1);
        let record = Proc::new(id, child.pid, Some(child.master.as_raw_fd()), spec.size());
        if let Err(e) = slot.state.add_proc(&record) {
            return error(ErrorCode::SpawnFailed, e.code());
        }
        let live = Live {
            journal: spec.journal().clone(),
            pid: child.pid,
            master: Some(child.master),
            input: Vec::new(),
        };
        self.live.insert(id, live);
        Some(Reply::Spawned {
            id: ProcId::from_raw(id),
            pid: child.pid,
        })
    }

    fn list(&self) -> Vec<JournalInfo> {
        let info = |(id, s): (&JournalId, &Slot)| {
            let procs = s.state.procs().into_iter().map(|p| {
                let exit = p.exit().map(status_to_wire);
                ProcInfo::new(ProcId::from_raw(p.id()), p.pid(), p.size(), exit)
            });
            let (start, end) = s.state.range();
            let range = (Offset::from_raw(start), Offset::from_raw(end));
            JournalInfo::new(id.clone(), s.state.meta().to_vec(), range, procs.collect())
        };
        self.journals.iter().map(info).collect()
    }

    fn input(&mut self, id: ProcId, bytes: &[u8]) -> Answer {
        let Some(p) = self.live.get_mut(&id.raw()).filter(|p| p.master.is_some()) else {
            return error(ErrorCode::NoSuchProc, "input");
        };
        let room = INPUT_MAX.saturating_sub(p.input.len());
        p.input
            .extend_from_slice(bytes.get(..room).unwrap_or(bytes));
        self.write_input(id.raw());
        None
    }

    fn resize(&mut self, id: ProcId, cols: u16, rows: u16) -> Answer {
        let Some(p) = self.live.get(&id.raw()) else {
            return error(ErrorCode::NoSuchProc, "resize");
        };
        let Some(master) = &p.master else {
            return error(ErrorCode::NoSuchProc, "resize: exited");
        };
        if cols == 0 || rows == 0 || pty::resize(master, cols, rows).is_err() {
            return error(ErrorCode::Malformed, "resize");
        }
        let slot = self.journals.get_mut(&p.journal)?;
        let record = slot
            .state
            .procs()
            .into_iter()
            .find(|r| r.id() == id.raw())?;
        slot.state.update_proc(&record.with_size((cols, rows)));
        None
    }

    fn signal(&mut self, id: ProcId, signo: i32) -> Answer {
        let Some(p) = self.live.get(&id.raw()) else {
            return error(ErrorCode::NoSuchProc, "signal");
        };
        let pid = i32::try_from(p.pid).ok().and_then(Pid::from_raw);
        match (pid, Signal::from_named_raw(signo)) {
            (Some(pid), Some(sig)) => match rustix::process::kill_process(pid, sig) {
                Ok(()) => None,
                Err(_) => error(ErrorCode::NoSuchProc, "signal"),
            },
            _ => error(ErrorCode::Malformed, "signal number"),
        }
    }

    fn drop_journal(&mut self, journal: JournalId) -> Answer {
        if !self.journals.contains_key(&journal) {
            return error(ErrorCode::NoSuchJournal, "drop");
        }
        if self.live.values().any(|p| p.journal == journal) {
            return error(ErrorCode::Busy, "a process of the journal lives");
        }
        self.journals.remove(&journal);
        Some(Reply::Dropped { journal })
    }
}
