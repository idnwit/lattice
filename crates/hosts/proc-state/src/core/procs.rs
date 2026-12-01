//! The process table: [`PROC_SLOTS`] records per journal (14-proc-state.md, rule 9).

use super::{Layout, PROC_REC, PROC_SLOTS, Status, get, i32_at, put, u16_at, u32_at, u64_at};
use crate::Error;

/// Record field positions.
mod r {
    pub(super) const USED: usize = 0;
    pub(super) const EXIT_KIND: usize = 1;
    pub(super) const COLS: usize = 2;
    pub(super) const ROWS: usize = 4;
    pub(super) const PID: usize = 8;
    pub(super) const MASTER: usize = 12;
    pub(super) const EXIT: usize = 16;
    pub(super) const ID: usize = 24;
}

/// One process of a journal: what `List` reports and what `--resume` rebuilds from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Proc {
    id: u64,
    pid: u32,
    master: Option<i32>,
    size: (u16, u16),
    exit: Option<Status>,
}

impl Proc {
    /// A live process `id` with OS `pid`, PTY master fd number `master` and size `(cols, rows)`.
    pub fn new(id: u64, pid: u32, master: Option<i32>, size: (u16, u16)) -> Self {
        Self {
            id,
            pid,
            master,
            size,
            exit: None,
        }
    }

    /// The same record with another PTY size.
    #[must_use]
    pub fn with_size(self, size: (u16, u16)) -> Self {
        Self { size, ..self }
    }

    /// The same record with its master closed.
    #[must_use]
    pub fn without_master(self) -> Self {
        Self {
            master: None,
            ..self
        }
    }

    /// The same record, exited with `status`; its master is closed.
    #[must_use]
    pub fn exited(self, status: Status) -> Self {
        Self {
            exit: Some(status),
            master: None,
            ..self
        }
    }

    /// Process id assigned by the daemon.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// OS pid.
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// PTY master fd number, while it is open.
    pub fn master(&self) -> Option<i32> {
        self.master
    }

    /// PTY size `(cols, rows)`.
    pub fn size(&self) -> (u16, u16) {
        self.size
    }

    /// Exit status once it ended.
    pub fn exit(&self) -> Option<Status> {
        self.exit
    }
}

fn slot_at(lay: &Layout, slot: u16) -> usize {
    lay.procs_at
        .saturating_add(usize::from(slot).saturating_mul(PROC_REC))
}

fn used(buf: &[u8], at: usize) -> bool {
    get::<1>(buf, at.saturating_add(r::USED)) == [1]
}

fn load(buf: &[u8], at: usize) -> Proc {
    let field = |f: usize| at.saturating_add(f);
    let code = i32_at(buf, field(r::EXIT));
    let exit = match get::<1>(buf, field(r::EXIT_KIND)) {
        [1] => Some(Status::Code(code)),
        [2] => Some(Status::Signal(code)),
        _ => None,
    };
    let master = Some(i32_at(buf, field(r::MASTER))).filter(|fd| *fd >= 0);
    Proc {
        id: u64_at(buf, field(r::ID)),
        pid: u32_at(buf, field(r::PID)),
        master,
        size: (u16_at(buf, field(r::COLS)), u16_at(buf, field(r::ROWS))),
        exit,
    }
}

fn store(buf: &mut [u8], at: usize, p: &Proc) {
    let (kind, code) = match p.exit {
        None => (0, 0),
        Some(Status::Code(c)) => (1, c),
        Some(Status::Signal(s)) => (2, s),
    };
    let field = |f: usize| at.saturating_add(f);
    put(buf, field(r::USED), &[1, kind]);
    put(buf, field(r::COLS), &p.size.0.to_le_bytes());
    put(buf, field(r::ROWS), &p.size.1.to_le_bytes());
    put(buf, field(r::PID), &p.pid.to_le_bytes());
    put(buf, field(r::MASTER), &p.master.unwrap_or(-1).to_le_bytes());
    put(buf, field(r::EXIT), &code.to_le_bytes());
    put(buf, field(r::ID), &p.id.to_le_bytes());
}

/// Adds a process record.
///
/// # Errors
///
/// [`Error::Slots`] when every slot holds a process (rule 9).
pub(crate) fn add_proc(buf: &mut [u8], lay: &Layout, p: &Proc) -> Result<(), Error> {
    let free = (0..PROC_SLOTS)
        .map(|s| slot_at(lay, s))
        .find(|at| !used(buf, *at))
        .ok_or(Error::Slots)?;
    store(buf, free, p);
    Ok(())
}

/// Replaces the record with `p`'s id. Returns `false` when there is none.
pub(crate) fn update_proc(buf: &mut [u8], lay: &Layout, p: &Proc) -> bool {
    let slot = (0..PROC_SLOTS)
        .map(|s| slot_at(lay, s))
        .find(|at| used(buf, *at) && load(buf, *at).id == p.id);
    slot.map(|at| store(buf, at, p)).is_some()
}

/// Every process record, by id.
pub(crate) fn procs(buf: &[u8], lay: &Layout) -> Vec<Proc> {
    let mut all: Vec<Proc> = (0..PROC_SLOTS)
        .map(|s| slot_at(lay, s))
        .filter(|at| used(buf, *at))
        .map(|at| load(buf, at))
        .collect();
    all.sort_by_key(|p| p.id);
    all
}
