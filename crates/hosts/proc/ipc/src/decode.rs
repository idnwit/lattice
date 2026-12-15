use lattice_proc_wire::{Fields, Frame, FrameError};

use crate::error::ErrorCode;
use crate::ids::{Epoch, JournalId, Offset, ProcId, Seq};
use crate::reply::{JournalInfo, ProcessInfo, Reply};
use crate::request::{Request, SpawnSpec};
use crate::tags::{tag, ty};
use crate::types::{
    CloseMode, EntryKind, ExitStatus, Size, TemplateName, valid_signo, validate_hello,
};

/// Parses a request frame. Unknown tags are ignored and the last copy of a
/// non-repeated tag wins.
///
/// # Errors
///
/// [`FrameError`] on nonzero flags, malformed TLV, a missing tag, a wrong
/// value width, invalid UTF-8, or an out-of-range value. An unknown type
/// returns `Ok(None)`: the daemon answers `Error{unsupported}`.
pub fn decode_request(frame: &Frame) -> Result<Option<Request>, FrameError> {
    if frame.flags() != 0 {
        return Err(FrameError::BadFlags);
    }
    let fields = Fields::of(frame)?;
    let request = match frame.msg_type() {
        ty::HELLO => {
            let version = fields.u16(tag::VERSION)?;
            let features = fields.u64(tag::FEATURES)?;
            validate_hello(version, features)?;
            Request::Hello { version, features }
        }
        ty::OPEN => Request::Open {
            journal: journal(&fields)?,
            meta: fields.req(tag::META)?.to_vec(),
            budget: fields.u64(tag::BUDGET)?,
        },
        ty::SPAWN => Request::Spawn(decode_spawn(&fields)?),
        ty::LIST => Request::List,
        ty::INPUT => decode_input(&fields)?,
        ty::RESIZE => decode_resize(&fields)?,
        ty::SIGNAL => decode_signal(&fields)?,
        ty::SUBSCRIBE | ty::UNSUBSCRIBE | ty::TRIM | ty::DROP | ty::CLOSE | ty::WAIT => {
            return decode_journal_request(frame.msg_type(), &fields);
        }
        _ => return Ok(None),
    };
    Ok(Some(request))
}

fn decode_journal_request(
    msg_type: u16,
    fields: &Fields<'_>,
) -> Result<Option<Request>, FrameError> {
    let request = match msg_type {
        ty::SUBSCRIBE => Request::Subscribe {
            journal: journal(fields)?,
            from_off: Offset::new(fields.u64(tag::OFFSET)?),
        },
        ty::UNSUBSCRIBE => Request::Unsubscribe {
            journal: journal(fields)?,
        },
        ty::TRIM => Request::Trim {
            journal: journal(fields)?,
            upto: Offset::new(fields.u64(tag::UPTO)?),
        },
        ty::DROP => Request::Drop {
            journal: journal(fields)?,
        },
        ty::CLOSE => Request::Close {
            journal: journal(fields)?,
            mode: CloseMode::from_raw(fields.u8(tag::MODE)?)
                .ok_or(FrameError::BadValue(tag::MODE))?,
        },
        ty::WAIT => Request::Wait {
            journal: journal(fields)?,
        },
        _ => return Ok(None),
    };
    Ok(Some(request))
}

fn decode_spawn(fields: &Fields<'_>) -> Result<SpawnSpec, FrameError> {
    let journal = journal(fields)?;
    let template = fields.str(tag::TEMPLATE)?.to_owned();
    let argv = utf8_list(fields, tag::ARGV)?;
    let env = utf8_list(fields, tag::ENV)?;
    let cwd = fields.str(tag::CWD)?.to_owned();
    let cols = fields.u16(tag::COLS)?;
    let rows = fields.u16(tag::ROWS)?;
    let proc = proc_id(fields)?;
    let epoch = epoch(fields)?;
    SpawnSpec::try_new(journal, template, argv, env, cwd, cols, rows, proc, epoch)
}

fn utf8_list(fields: &Fields<'_>, field_tag: u16) -> Result<Vec<String>, FrameError> {
    fields
        .all(field_tag)
        .map(|bytes| {
            std::str::from_utf8(bytes)
                .map(str::to_owned)
                .map_err(|_| FrameError::InvalidUtf8(field_tag))
        })
        .collect()
}

fn decode_input(fields: &Fields<'_>) -> Result<Request, FrameError> {
    Ok(Request::Input {
        journal: journal(fields)?,
        proc: proc_id(fields)?,
        epoch: epoch(fields)?,
        bytes: fields.req(tag::BYTES)?.to_vec(),
    })
}

fn decode_resize(fields: &Fields<'_>) -> Result<Request, FrameError> {
    Ok(Request::Resize {
        journal: journal(fields)?,
        proc: proc_id(fields)?,
        epoch: epoch(fields)?,
        size: Size::try_new(fields.u16(tag::COLS)?, fields.u16(tag::ROWS)?)?,
    })
}

fn decode_signal(fields: &Fields<'_>) -> Result<Request, FrameError> {
    let signo = fields.i32(tag::SIGNO)?;
    if !valid_signo(signo) {
        return Err(FrameError::BadValue(tag::SIGNO));
    }
    Ok(Request::Signal {
        journal: journal(fields)?,
        proc: proc_id(fields)?,
        epoch: epoch(fields)?,
        signo,
    })
}

/// Parses a reply frame. Same rules as [`decode_request`].
///
/// # Errors
///
/// [`FrameError`] on nonzero flags, malformed TLV, a missing tag, a wrong
/// value width, invalid UTF-8, or an out-of-range value.
pub fn decode_reply(frame: &Frame) -> Result<Option<Reply>, FrameError> {
    if frame.flags() != 0 {
        return Err(FrameError::BadFlags);
    }
    let fields = Fields::of(frame)?;
    let reply = match frame.msg_type() {
        ty::R_HELLO => {
            let version = fields.u16(tag::VERSION)?;
            let features = fields.u64(tag::FEATURES)?;
            validate_hello(version, features)?;
            Reply::Hello { version, features }
        }
        ty::R_OPENED => decode_opened(&fields)?,
        ty::R_SPAWNED => decode_spawned(&fields)?,
        ty::R_JOURNALS => decode_journals(&fields)?,
        ty::R_ENTRY => decode_entry(&fields)?,
        ty::R_GAP => Reply::Gap {
            journal: journal(&fields)?,
            new_start: Offset::new(fields.u64(tag::NEW_START)?),
        },
        ty::R_TRIMMED => Reply::Trimmed {
            journal: journal(&fields)?,
            start_off: Offset::new(fields.u64(tag::OFFSET)?),
        },
        ty::R_ERROR => Reply::Error {
            code: ErrorCode::from_raw(fields.u16(tag::CODE)?)
                .ok_or(FrameError::BadValue(tag::CODE))?,
            msg: fields.str(tag::MSG)?.to_owned(),
        },
        ty::R_DROPPED | ty::R_CLOSED | ty::R_WAITED => {
            return decode_journal_reply(frame.msg_type(), &fields);
        }
        ty::R_INPUT_ACK => Reply::InputAck {
            journal: journal(&fields)?,
            proc: proc_id(&fields)?,
            epoch: epoch(&fields)?,
        },
        _ => return Ok(None),
    };
    Ok(Some(reply))
}

fn decode_journal_reply(msg_type: u16, fields: &Fields<'_>) -> Result<Option<Reply>, FrameError> {
    let journal = journal(fields)?;
    let reply = match msg_type {
        ty::R_DROPPED => Reply::Dropped { journal },
        ty::R_CLOSED => Reply::Closed { journal },
        ty::R_WAITED => Reply::Waited { journal },
        _ => return Ok(None),
    };
    Ok(Some(reply))
}

fn decode_opened(fields: &Fields<'_>) -> Result<Reply, FrameError> {
    Ok(Reply::Opened {
        journal: journal(fields)?,
        start_off: Offset::new(fields.u64(tag::OFFSET)?),
        end_off: Offset::new(fields.u64(tag::END_OFF)?),
        start_seq: Seq::new(fields.u64(tag::START_SEQ)?),
        next_seq: Seq::new(fields.u64(tag::NEXT_SEQ)?),
    })
}

fn decode_spawned(fields: &Fields<'_>) -> Result<Reply, FrameError> {
    Ok(Reply::Spawned {
        journal: journal(fields)?,
        proc: proc_id(fields)?,
        epoch: epoch(fields)?,
        pid: fields.u32(tag::PID)?,
        template: TemplateName::try_new(fields.str(tag::TEMPLATE)?.to_owned())?,
    })
}

fn decode_journals(fields: &Fields<'_>) -> Result<Reply, FrameError> {
    let mut infos = Vec::new();
    let mut previous: Option<JournalId> = None;
    for bytes in fields.all(tag::JOURNAL_INFO) {
        let info = decode_journal_info(bytes)?;
        if let Some(prev) = previous
            && prev.as_bytes() >= info.journal().as_bytes()
        {
            return Err(FrameError::BadValue(tag::JOURNAL_INFO));
        }
        previous = Some(info.journal());
        infos.push(info);
    }
    Ok(Reply::Journals(infos))
}

fn decode_journal_info(bytes: &[u8]) -> Result<JournalInfo, FrameError> {
    let fields = Fields::parse(bytes)?;
    let processes = fields
        .all(tag::PROC_INFO)
        .map(decode_process_info)
        .collect::<Result<Vec<_>, _>>()?;
    JournalInfo::try_new(
        journal(&fields)?,
        fields.req(tag::META)?.to_vec(),
        Offset::new(fields.u64(tag::OFFSET)?),
        Offset::new(fields.u64(tag::END_OFF)?),
        Seq::new(fields.u64(tag::START_SEQ)?),
        Seq::new(fields.u64(tag::NEXT_SEQ)?),
        processes,
    )
}

fn decode_process_info(bytes: &[u8]) -> Result<ProcessInfo, FrameError> {
    let fields = Fields::parse(bytes)?;
    Ok(ProcessInfo::new(
        proc_id(&fields)?,
        epoch(&fields)?,
        TemplateName::try_new(fields.str(tag::TEMPLATE)?.to_owned())?,
        fields.u32(tag::PID)?,
        Size::try_new(fields.u16(tag::COLS)?, fields.u16(tag::ROWS)?)?,
        decode_optional_exit(&fields)?,
    ))
}

fn decode_entry(fields: &Fields<'_>) -> Result<Reply, FrameError> {
    Ok(Reply::Entry {
        journal: journal(fields)?,
        offset: Offset::new(fields.u64(tag::OFFSET)?),
        seq: Seq::new(fields.u64(tag::SEQ)?),
        proc: proc_id(fields)?,
        epoch: epoch(fields)?,
        kind: decode_entry_kind(fields)?,
    })
}

fn decode_entry_kind(fields: &Fields<'_>) -> Result<EntryKind, FrameError> {
    match fields.u8(tag::KIND)? {
        1 => Ok(EntryKind::Output {
            bytes: fields.req(tag::BYTES)?.to_vec(),
        }),
        2 => Ok(EntryKind::Exit {
            status: decode_optional_exit(fields)?.ok_or(FrameError::MissingTag(tag::EXIT))?,
        }),
        3 => Ok(EntryKind::Resize {
            size: Size::try_new(fields.u16(tag::COLS)?, fields.u16(tag::ROWS)?)?,
        }),
        _ => Err(FrameError::BadValue(tag::KIND)),
    }
}

fn decode_optional_exit(fields: &Fields<'_>) -> Result<Option<ExitStatus>, FrameError> {
    match fields.get(tag::EXIT) {
        Some(bytes) => parse_exit(bytes).map(Some),
        None => Ok(None),
    }
}

fn parse_exit(bytes: &[u8]) -> Result<ExitStatus, FrameError> {
    let (kind, rest) = bytes.split_first().ok_or(FrameError::BadValue(tag::EXIT))?;
    let raw: [u8; 4] = rest
        .try_into()
        .map_err(|_| FrameError::BadValue(tag::EXIT))?;
    let value = i32::from_be_bytes(raw);
    match kind {
        0 => Ok(ExitStatus::Code(value)),
        1 => Ok(ExitStatus::Signal(value)),
        _ => Err(FrameError::BadValue(tag::EXIT)),
    }
}

fn journal(fields: &Fields<'_>) -> Result<JournalId, FrameError> {
    JournalId::try_new(fields.req(tag::JOURNAL)?)
}

fn proc_id(fields: &Fields<'_>) -> Result<ProcId, FrameError> {
    ProcId::try_new(fields.u64(tag::PROC)?)
}

fn epoch(fields: &Fields<'_>) -> Result<Epoch, FrameError> {
    Epoch::try_new(fields.u64(tag::EPOCH)?)
}
