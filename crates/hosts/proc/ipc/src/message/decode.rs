//! v1 decoders (04-worker.md, Local IPC). Unknown tags are skipped; the last copy of a
//! non-repeated tag wins.

use super::codec::{ERROR_CODES, tag, ty};
use super::{JournalInfo, OpenSpec, ProcInfo, Reply, Request, SpawnSpec};
use crate::ids::{EntryKind, ErrorCode, ExitStatus, JournalId, Offset, ProcId};
use lattice_proc_wire::{Fields, Frame, FrameError};

/// The `OFFSET` field.
fn off(f: &Fields<'_>) -> Result<Offset, FrameError> {
    f.u64(tag::OFFSET).map(Offset::from_raw)
}

/// The `PROC` field.
fn proc(f: &Fields<'_>) -> Result<ProcId, FrameError> {
    f.u64(tag::PROC).map(ProcId::from_raw)
}

/// The `JOURNAL` field.
fn journal(f: &Fields<'_>) -> Result<JournalId, FrameError> {
    JournalId::try_new(f.req(tag::JOURNAL)?.to_vec())
}

/// The optional `EXIT` field.
fn exit(f: &Fields<'_>) -> Result<Option<ExitStatus>, FrameError> {
    let Some(v) = f.get(tag::EXIT) else {
        return Ok(None);
    };
    let Some((kind, rest)) = v.split_first() else {
        return Err(FrameError::BadValue(tag::EXIT));
    };
    let n = <[u8; 4]>::try_from(rest).map_err(|_| FrameError::BadValue(tag::EXIT))?;
    let n = i32::from_be_bytes(n);
    match kind {
        0 => Ok(Some(ExitStatus::Code(n))),
        1 => Ok(Some(ExitStatus::Signal(n))),
        _ => Err(FrameError::BadValue(tag::EXIT)),
    }
}

/// Parses a request frame. Unknown tags are ignored.
///
/// # Errors
///
/// [`FrameError`] on a missing or malformed field. An unknown type returns
/// `Ok(None)`: the server answers `Error{Unsupported}` and keeps the connection.
pub fn decode_request(frame: &Frame) -> Result<Option<Request>, FrameError> {
    let f = Fields::of(frame)?;
    let req = match frame.msg_type() {
        ty::HELLO => Request::Hello {
            version: f.u16(tag::VERSION)?,
            features: f.u64(tag::FEATURES)?,
        },
        ty::OPEN => Request::Open(OpenSpec::try_new(
            journal(&f)?,
            f.req(tag::META)?.to_vec(),
            f.u64(tag::BUDGET)?,
        )?),
        ty::SPAWN => Request::Spawn(decode_spawn(&f)?),
        ty::LIST => Request::List,
        ty::SUBSCRIBE => Request::Subscribe {
            journal: journal(&f)?,
            from_off: off(&f)?,
        },
        ty::UNSUBSCRIBE => Request::Unsubscribe {
            journal: journal(&f)?,
        },
        ty::TRIM => Request::Trim {
            journal: journal(&f)?,
            upto: off(&f)?,
        },
        ty::INPUT => Request::Input {
            id: proc(&f)?,
            bytes: f.req(tag::BYTES)?.to_vec(),
        },
        ty::RESIZE => Request::Resize {
            id: proc(&f)?,
            cols: f.u16(tag::COLS)?,
            rows: f.u16(tag::ROWS)?,
        },
        ty::SIGNAL => Request::Signal {
            id: proc(&f)?,
            signo: f.fixed(tag::SIGNO).map(i32::from_be_bytes)?,
        },
        ty::DROP => Request::Drop {
            journal: journal(&f)?,
        },
        ty::UPGRADE => Request::Upgrade {
            path: f.req(tag::PATH)?.to_vec(),
        },
        _ => return Ok(None),
    };
    Ok(Some(req))
}

fn decode_spawn(f: &Fields<'_>) -> Result<SpawnSpec, FrameError> {
    let argv = f.all(tag::ARGV).map(<[u8]>::to_vec).collect();
    let mut spec = SpawnSpec::try_new(
        journal(f)?,
        argv,
        f.req(tag::CWD)?.to_vec(),
        f.u16(tag::COLS)?,
        f.u16(tag::ROWS)?,
    )?;
    for kv in f.all(tag::ENV) {
        let eq = kv.iter().position(|b| *b == b'=');
        let (name, value) = kv
            .split_at_checked(eq.ok_or(FrameError::BadValue(tag::ENV))?)
            .ok_or(FrameError::BadValue(tag::ENV))?;
        let value = value.get(1..).ok_or(FrameError::BadValue(tag::ENV))?;
        spec = spec.with_env(name.to_vec(), value.to_vec())?;
    }
    Ok(spec)
}

/// Parses a reply frame. Same rules as [`decode_request`].
///
/// # Errors
///
/// [`FrameError`] on a missing or malformed field.
pub fn decode_reply(frame: &Frame) -> Result<Option<Reply>, FrameError> {
    let f = Fields::of(frame)?;
    let reply = match frame.msg_type() {
        ty::R_HELLO => Reply::Hello {
            version: f.u16(tag::VERSION)?,
            features: f.u64(tag::FEATURES)?,
            proc_version: f
                .get(tag::PROC_VERSION)
                .map(|v| String::from_utf8_lossy(v).into_owned()),
        },
        ty::R_OPENED => Reply::Opened {
            journal: journal(&f)?,
        },
        ty::R_SPAWNED => Reply::Spawned {
            id: proc(&f)?,
            pid: f.fixed(tag::PID).map(u32::from_be_bytes)?,
        },
        ty::R_JOURNALS => Reply::Journals(
            f.all(tag::JOURNAL_INFO)
                .map(decode_info)
                .collect::<Result<_, _>>()?,
        ),
        ty::R_ENTRY => Reply::Entry {
            journal: journal(&f)?,
            off: off(&f)?,
            entry: decode_entry(&f)?,
        },
        ty::R_GAP => Reply::Gap {
            journal: journal(&f)?,
            new_start: off(&f)?,
        },
        ty::R_TRIMMED => Reply::Trimmed {
            journal: journal(&f)?,
            start_off: off(&f)?,
        },
        ty::R_DROPPED => Reply::Dropped {
            journal: journal(&f)?,
        },
        ty::R_UPGRADING => Reply::Upgrading,
        ty::R_ERROR => Reply::Error {
            code: decode_error_code(f.u16(tag::CODE)?)?,
            msg: String::from_utf8_lossy(f.get(tag::MSG).unwrap_or_default()).into_owned(),
        },
        _ => return Ok(None),
    };
    Ok(Some(reply))
}

fn decode_error_code(raw: u16) -> Result<ErrorCode, FrameError> {
    let pos = usize::from(raw.checked_sub(1).ok_or(FrameError::BadValue(tag::CODE))?);
    ERROR_CODES
        .get(pos)
        .copied()
        .ok_or(FrameError::BadValue(tag::CODE))
}

fn decode_entry(f: &Fields<'_>) -> Result<EntryKind, FrameError> {
    let proc = proc(f)?;
    match f.req(tag::KIND)? {
        [1] => Ok(EntryKind::Out {
            proc,
            bytes: f.req(tag::BYTES)?.to_vec(),
        }),
        [2] => Ok(EntryKind::Exit {
            proc,
            status: exit(f)?.ok_or(FrameError::MissingTag(tag::EXIT))?,
        }),
        _ => Err(FrameError::BadValue(tag::KIND)),
    }
}

fn decode_info(bytes: &[u8]) -> Result<JournalInfo, FrameError> {
    let f = Fields::parse(bytes)?;
    let procs = f
        .all(tag::PROC_INFO)
        .map(|b| {
            let p = Fields::parse(b)?;
            Ok(ProcInfo::new(
                proc(&p)?,
                p.fixed(tag::PID).map(u32::from_be_bytes)?,
                (p.u16(tag::COLS)?, p.u16(tag::ROWS)?),
                exit(&p)?,
            ))
        })
        .collect::<Result<_, FrameError>>()?;
    Ok(JournalInfo::new(
        journal(&f)?,
        f.req(tag::META)?.to_vec(),
        (off(&f)?, Offset::from_raw(f.u64(tag::END_OFF)?)),
        procs,
    ))
}
