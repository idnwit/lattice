use lattice_proc_wire::{FrameError, Payload};

use crate::ids::{Epoch, JournalId, Offset, ProcId, ProcRef, Seq};
use crate::reply::{JournalInfo, ProcessInfo, Reply};
use crate::request::{Request, SpawnSpec};
use crate::tags::{tag, ty};
use crate::types::{EntryKind, ExitStatus, Size, TemplateName, validate_hello};

/// Appends one framed request to `out`.
///
/// # Errors
///
/// [`FrameError::TooLong`] when the TLV payload exceeds the frame limit.
pub fn encode_request(request: &Request, out: &mut Vec<u8>) -> Result<(), FrameError> {
    match request {
        Request::Hello { version, features } => {
            validate_hello(*version, *features)?;
            Payload::new()
                .u16(tag::VERSION, *version)
                .u64(tag::FEATURES, *features)
                .frame(ty::HELLO, out)
        }
        Request::Open {
            journal,
            meta,
            budget,
        } => journal_payload(*journal)
            .bytes(tag::META, meta)
            .u64(tag::BUDGET, *budget)
            .frame(ty::OPEN, out),
        Request::Spawn(spec) => encode_spawn(spec).frame(ty::SPAWN, out),
        Request::List => Payload::new().frame(ty::LIST, out),
        Request::Subscribe { journal, from_off } => {
            encode_journal_u64(ty::SUBSCRIBE, *journal, tag::OFFSET, from_off.raw(), out)
        }
        Request::Unsubscribe { journal } => journal_payload(*journal).frame(ty::UNSUBSCRIBE, out),
        Request::Trim { journal, upto } => {
            encode_journal_u64(ty::TRIM, *journal, tag::UPTO, upto.raw(), out)
        }
        Request::Drop { journal } => journal_payload(*journal).frame(ty::DROP, out),
        Request::Close { journal, mode } => journal_payload(*journal)
            .bytes(tag::MODE, &[mode.raw()])
            .frame(ty::CLOSE, out),
        Request::Wait { journal } => journal_payload(*journal).frame(ty::WAIT, out),
        Request::Input {
            journal,
            proc,
            epoch,
            bytes,
        } => encode_input(*journal, *proc, *epoch, bytes, out),
        Request::Resize {
            journal,
            proc,
            epoch,
            size,
        } => encode_resize(*journal, *proc, *epoch, *size, out),
        Request::Signal {
            journal,
            proc,
            epoch,
            signo,
        } => encode_signal(*journal, *proc, *epoch, *signo, out),
    }
}

fn encode_input(
    journal: JournalId,
    proc: ProcId,
    epoch: Epoch,
    bytes: &[u8],
    out: &mut Vec<u8>,
) -> Result<(), FrameError> {
    journal_payload(journal)
        .u64(tag::PROC, proc.raw())
        .u64(tag::EPOCH, epoch.raw())
        .bytes(tag::BYTES, bytes)
        .frame(ty::INPUT, out)
}

fn encode_resize(
    journal: JournalId,
    proc: ProcId,
    epoch: Epoch,
    size: Size,
    out: &mut Vec<u8>,
) -> Result<(), FrameError> {
    journal_payload(journal)
        .u64(tag::PROC, proc.raw())
        .u64(tag::EPOCH, epoch.raw())
        .u16(tag::COLS, size.cols())
        .u16(tag::ROWS, size.rows())
        .frame(ty::RESIZE, out)
}

fn encode_signal(
    journal: JournalId,
    proc: ProcId,
    epoch: Epoch,
    signo: i32,
    out: &mut Vec<u8>,
) -> Result<(), FrameError> {
    journal_payload(journal)
        .u64(tag::PROC, proc.raw())
        .u64(tag::EPOCH, epoch.raw())
        .i32(tag::SIGNO, signo)
        .frame(ty::SIGNAL, out)
}

fn encode_spawn(spec: &SpawnSpec) -> Payload {
    let mut payload =
        journal_payload(spec.journal()).bytes(tag::TEMPLATE, spec.template().as_bytes());
    for arg in spec.argv() {
        payload = payload.bytes(tag::ARGV, arg.as_bytes());
    }
    for entry in spec.env() {
        payload = payload.bytes(tag::ENV, entry.as_bytes());
    }
    payload
        .bytes(tag::CWD, spec.cwd().as_bytes())
        .u16(tag::COLS, spec.cols())
        .u16(tag::ROWS, spec.rows())
        .u64(tag::PROC, spec.proc().raw())
        .u64(tag::EPOCH, spec.epoch().raw())
}

/// Appends one framed reply to `out`.
///
/// # Errors
///
/// [`FrameError::TooLong`] when the TLV payload exceeds the frame limit.
pub fn encode_reply(reply: &Reply, out: &mut Vec<u8>) -> Result<(), FrameError> {
    match reply {
        Reply::Hello { version, features } => {
            validate_hello(*version, *features)?;
            Payload::new()
                .u16(tag::VERSION, *version)
                .u64(tag::FEATURES, *features)
                .frame(ty::R_HELLO, out)
        }
        Reply::Opened {
            journal,
            start_off,
            end_off,
            start_seq,
            next_seq,
        } => encode_opened(*journal, *start_off, *end_off, *start_seq, *next_seq, out),
        Reply::Spawned {
            journal,
            proc,
            epoch,
            pid,
            template,
        } => encode_spawned(*journal, *proc, *epoch, *pid, template, out),
        Reply::Journals(list) => encode_journals(list, out),
        Reply::Entry {
            journal,
            offset,
            seq,
            proc,
            epoch,
            kind,
        } => encode_entry(*journal, *offset, *seq, *proc, *epoch, kind, out),
        Reply::Gap { journal, new_start } => {
            encode_journal_u64(ty::R_GAP, *journal, tag::NEW_START, new_start.raw(), out)
        }
        Reply::Trimmed { journal, start_off } => {
            encode_journal_u64(ty::R_TRIMMED, *journal, tag::OFFSET, start_off.raw(), out)
        }
        Reply::Dropped { journal } => journal_payload(*journal).frame(ty::R_DROPPED, out),
        Reply::Closed { journal } => journal_payload(*journal).frame(ty::R_CLOSED, out),
        Reply::Waited { journal } => journal_payload(*journal).frame(ty::R_WAITED, out),
        Reply::InputAck {
            journal,
            proc,
            epoch,
        } => journal_payload(*journal)
            .u64(tag::PROC, proc.raw())
            .u64(tag::EPOCH, epoch.raw())
            .frame(ty::R_INPUT_ACK, out),
        Reply::Error { code, msg } => Payload::new()
            .u16(tag::CODE, code.raw())
            .bytes(tag::MSG, msg.as_bytes())
            .frame(ty::R_ERROR, out),
    }
}

fn encode_opened(
    journal: JournalId,
    start_off: Offset,
    end_off: Offset,
    start_seq: Seq,
    next_seq: Seq,
    out: &mut Vec<u8>,
) -> Result<(), FrameError> {
    journal_payload(journal)
        .u64(tag::OFFSET, start_off.raw())
        .u64(tag::END_OFF, end_off.raw())
        .u64(tag::START_SEQ, start_seq.raw())
        .u64(tag::NEXT_SEQ, next_seq.raw())
        .frame(ty::R_OPENED, out)
}

fn encode_spawned(
    journal: JournalId,
    proc: ProcId,
    epoch: Epoch,
    pid: u32,
    template: &TemplateName,
    out: &mut Vec<u8>,
) -> Result<(), FrameError> {
    journal_payload(journal)
        .u64(tag::PROC, proc.raw())
        .u64(tag::EPOCH, epoch.raw())
        .u32(tag::PID, pid)
        .bytes(tag::TEMPLATE, template.as_str().as_bytes())
        .frame(ty::R_SPAWNED, out)
}

fn journal_payload(journal: JournalId) -> Payload {
    Payload::new().bytes(tag::JOURNAL, journal.as_bytes())
}

fn encode_journal_u64(
    msg_type: u16,
    journal: JournalId,
    field_tag: u16,
    value: u64,
    out: &mut Vec<u8>,
) -> Result<(), FrameError> {
    journal_payload(journal)
        .u64(field_tag, value)
        .frame(msg_type, out)
}

fn encode_journals(list: &[JournalInfo], out: &mut Vec<u8>) -> Result<(), FrameError> {
    validate_journal_order(list)?;
    let mut payload = Payload::new();
    for info in list {
        let record = encode_journal_record(info)?;
        payload = payload.bytes(tag::JOURNAL_INFO, &record);
    }
    payload.frame(ty::R_JOURNALS, out)
}

fn validate_journal_order(list: &[JournalInfo]) -> Result<(), FrameError> {
    let sorted = list
        .windows(2)
        .all(|pair| matches!(pair, [a, b] if a.journal().as_bytes() < b.journal().as_bytes()));
    if sorted {
        Ok(())
    } else {
        Err(FrameError::BadValue(tag::JOURNAL_INFO))
    }
}

fn encode_journal_record(info: &JournalInfo) -> Result<Vec<u8>, FrameError> {
    let mut payload = journal_payload(info.journal())
        .bytes(tag::META, info.meta())
        .u64(tag::OFFSET, info.start_off().raw())
        .u64(tag::END_OFF, info.end_off().raw())
        .u64(tag::START_SEQ, info.start_seq().raw())
        .u64(tag::NEXT_SEQ, info.next_seq().raw());
    for process in info.processes() {
        let record = encode_process_record(process)?;
        payload = payload.bytes(tag::PROC_INFO, &record);
    }
    payload.into_bytes()
}

fn encode_process_record(process: &ProcessInfo) -> Result<Vec<u8>, FrameError> {
    let base = Payload::new()
        .u64(tag::PROC, process.proc().raw())
        .u32(tag::PID, process.pid())
        .u64(tag::EPOCH, process.epoch().raw())
        .bytes(tag::TEMPLATE, process.template().as_str().as_bytes())
        .u16(tag::COLS, process.size().cols())
        .u16(tag::ROWS, process.size().rows());
    let payload = match process.exit() {
        Some(status) => base.bytes(tag::EXIT, &exit_bytes(status)),
        None => base,
    };
    payload.into_bytes()
}

fn encode_entry(
    journal: JournalId,
    offset: Offset,
    seq: Seq,
    proc: ProcId,
    epoch: Epoch,
    kind: &EntryKind,
    out: &mut Vec<u8>,
) -> Result<(), FrameError> {
    let proc_ref = ProcRef::new(proc, epoch);
    let base = journal_payload(journal)
        .u64(tag::OFFSET, offset.raw())
        .u64(tag::SEQ, seq.raw())
        .u64(tag::PROC, proc_ref.proc().raw())
        .u64(tag::EPOCH, proc_ref.epoch().raw());
    let payload = match kind {
        EntryKind::Output { bytes } => base.bytes(tag::KIND, &[1]).bytes(tag::BYTES, bytes),
        EntryKind::Exit { status } => base
            .bytes(tag::KIND, &[2])
            .bytes(tag::EXIT, &exit_bytes(*status)),
        EntryKind::Resize { size } => base
            .bytes(tag::KIND, &[3])
            .u16(tag::COLS, size.cols())
            .u16(tag::ROWS, size.rows()),
    };
    payload.frame(ty::R_ENTRY, out)
}

fn exit_bytes(status: ExitStatus) -> [u8; 5] {
    let (kind, value) = match status {
        ExitStatus::Code(code) => (0u8, code),
        ExitStatus::Signal(signal) => (1u8, signal),
    };
    let [b0, b1, b2, b3] = value.to_be_bytes();
    [kind, b0, b1, b2, b3]
}
