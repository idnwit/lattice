//! Contract tests: every v1 message survives encode then decode, strict
//! decoders reject malformed fields, and constructors enforce PR-40 bounds.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test harness helpers: a failure should abort the test"
)]

mod support;

use lattice_proc_ipc::{
    CloseMode, EntryKind, ErrorCode, ExitStatus, JournalId, JournalInfo, MAX_PTY_COLS,
    MAX_SPAWN_ARG_BYTES, MAX_SPAWN_ARGS, MAX_SPAWN_NAME_BYTES, Offset, PROC_JOURNAL_BUDGET_MAX,
    PROC_MAX_META_BYTES, PROC_MIN_JOURNAL_BUDGET, PROC_SLOTS, PROTOCOL_VERSION, ProcId,
    ProcessError, ProcessInfo, Reply, Request, SIGNAL_MIN, Seq, Signal, Size, SpawnSpec,
    TemplateName, decode_reply, decode_request, encode_reply, encode_request, valid_signo,
    validate_hello,
};
use lattice_proc_wire::{FrameDecoder, FrameError as WireError, MAX_FRAME_LEN, Payload};

fn frame_request(request: &Request) -> Vec<u8> {
    let mut wire = Vec::new();
    encode_request(request, &mut wire).unwrap();
    wire
}

fn frame_reply(reply: &Reply) -> Vec<u8> {
    let mut wire = Vec::new();
    encode_reply(reply, &mut wire).unwrap();
    wire
}

fn decode_request_frame(wire: &[u8]) -> Result<Option<Request>, WireError> {
    let mut decoder = FrameDecoder::new();
    decoder.push(wire);
    let frame = decoder.next_frame()?;
    decode_request(&frame.unwrap())
}

fn decode_reply_frame(wire: &[u8]) -> Result<Option<Reply>, WireError> {
    let mut decoder = FrameDecoder::new();
    decoder.push(wire);
    let frame = decoder.next_frame()?;
    decode_reply(&frame.unwrap())
}

#[test]
fn every_request_roundtrips() {
    for (name, request) in support::requests() {
        let decoded = decode_request_frame(&frame_request(&request)).unwrap();
        assert_eq!(decoded, Some(request), "case={name}");
    }
}

#[test]
fn every_reply_roundtrips() {
    for (name, reply) in support::replies() {
        let decoded = decode_reply_frame(&frame_reply(&reply)).unwrap();
        assert_eq!(decoded, Some(reply), "case={name}");
    }
}

#[test]
fn every_error_code_roundtrips() {
    let all = [
        ErrorCode::Unsupported,
        ErrorCode::Malformed,
        ErrorCode::NoSuchProc,
        ErrorCode::NoSuchJournal,
        ErrorCode::JournalExists,
        ErrorCode::Busy,
        ErrorCode::SpawnFailed,
        ErrorCode::StaleEpoch,
        ErrorCode::Closing,
    ];
    for code in all {
        let reply = Reply::Error {
            code,
            msg: format!("detail for {}", code.code()),
        };
        let decoded = decode_reply_frame(&frame_reply(&reply)).unwrap();
        assert_eq!(decoded, Some(reply), "case={}", code.code());
    }
}

#[test]
fn spawn_spec_exposes_all_fields() {
    let spec = support::spawn();
    assert_eq!(spec.journal(), support::journal(0x07));
    assert_eq!(spec.template(), "shell");
    let argv: Vec<&str> = spec.argv().iter().map(String::as_str).collect();
    assert_eq!(argv, ["/bin/sh", "-l"]);
    let env: Vec<&str> = spec.env().iter().map(String::as_str).collect();
    assert_eq!(env.len(), 3);
    assert_eq!(spec.cwd(), "/home/u");
    assert_eq!((spec.cols(), spec.rows()), (80, 24));
    assert_eq!(spec.proc(), support::proc_id(1));
    assert_eq!(spec.epoch(), support::epoch(1));
}

#[test]
fn spawn_spec_keeps_duplicate_env_and_splits_once() {
    let spec = SpawnSpec::try_new(
        support::journal(1),
        "shell".to_owned(),
        vec!["sh".to_owned()],
        vec!["A=1".to_owned(), "A=2=3".to_owned()],
        String::new(),
        1,
        1,
        support::proc_id(1),
        support::epoch(1),
    )
    .unwrap();
    assert_eq!(spec.env(), ["A=1", "A=2=3"]);
    for bad in ["A", "=1", "A\0B=1"] {
        assert_eq!(
            SpawnSpec::try_new(
                support::journal(1),
                "shell".to_owned(),
                Vec::new(),
                vec![bad.to_owned()],
                String::new(),
                1,
                1,
                support::proc_id(1),
                support::epoch(1),
            ),
            Err(WireError::BadValue(0x07)),
            "case={bad:?}"
        );
    }
}

#[test]
fn journal_and_process_info_expose_fields() {
    let proc_info = ProcessInfo::new(
        support::proc_id(4),
        support::epoch(5),
        support::template("shell"),
        900,
        support::size(100, 30),
        Some(ExitStatus::Code(0)),
    );
    assert_eq!(proc_info.proc(), support::proc_id(4));
    assert_eq!(proc_info.epoch(), support::epoch(5));
    assert_eq!(proc_info.template().as_str(), "shell");
    assert_eq!(proc_info.pid(), 900);
    assert_eq!(proc_info.size(), support::size(100, 30));
    assert_eq!(proc_info.exit(), Some(ExitStatus::Code(0)));
    assert_eq!(
        proc_info.proc_ref(),
        lattice_proc_ipc::ProcRef::new(support::proc_id(4), support::epoch(5))
    );
    let info = JournalInfo::try_new(
        support::journal(9),
        b"meta".to_vec(),
        Offset::new(2),
        Offset::new(8),
        Seq::new(1),
        Seq::new(3),
        vec![proc_info],
    )
    .unwrap();
    assert_eq!(info.journal(), support::journal(9));
    assert_eq!(info.meta(), b"meta".as_slice());
    assert_eq!(info.start_off(), Offset::new(2));
    assert_eq!(info.end_off(), Offset::new(8));
    assert_eq!(info.start_seq(), Seq::new(1));
    assert_eq!(info.next_seq(), Seq::new(3));
    assert_eq!(info.processes().len(), 1);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "single table of LP-21 JournalInfo bound cases"
)]
fn journal_info_enforces_lp_21_bounds_and_order() {
    let one = |raw| {
        ProcessInfo::new(
            support::proc_id(raw),
            support::epoch(raw),
            support::template("shell"),
            100 + raw as u32,
            support::size(80, 24),
            None,
        )
    };
    let bad_meta = vec![0u8; PROC_MAX_META_BYTES + 1];
    assert_eq!(
        JournalInfo::try_new(
            support::journal(1),
            bad_meta,
            Offset::new(0),
            Offset::new(0),
            Seq::new(0),
            Seq::new(0),
            Vec::new(),
        ),
        Err(WireError::BadValue(0x04))
    );
    assert_eq!(
        JournalInfo::try_new(
            support::journal(1),
            Vec::new(),
            Offset::new(5),
            Offset::new(4),
            Seq::new(0),
            Seq::new(0),
            Vec::new(),
        ),
        Err(WireError::BadValue(0x0C))
    );
    assert_eq!(
        JournalInfo::try_new(
            support::journal(1),
            Vec::new(),
            Offset::new(0),
            Offset::new(0),
            Seq::new(2),
            Seq::new(1),
            Vec::new(),
        ),
        Err(WireError::BadValue(0x1A))
    );
    assert_eq!(
        JournalInfo::try_new(
            support::journal(1),
            Vec::new(),
            Offset::new(0),
            Offset::new(0),
            Seq::new(0),
            Seq::new(0),
            vec![one(2), one(1)],
        ),
        Err(WireError::BadValue(0x16))
    );
    assert_eq!(
        JournalInfo::try_new(
            support::journal(1),
            Vec::new(),
            Offset::new(0),
            Offset::new(0),
            Seq::new(0),
            Seq::new(0),
            vec![one(1), one(1)],
        ),
        Err(WireError::BadValue(0x16))
    );
    let too_many: Vec<ProcessInfo> = (1..=u64::try_from(PROC_SLOTS).unwrap() + 1)
        .map(one)
        .collect();
    assert_eq!(
        JournalInfo::try_new(
            support::journal(1),
            Vec::new(),
            Offset::new(0),
            Offset::new(0),
            Seq::new(0),
            Seq::new(0),
            too_many,
        ),
        Err(WireError::BadValue(0x16))
    );
}

#[test]
fn journals_reply_requires_sorted_unique_journals() {
    let a = JournalId::from_bytes([1; 16]);
    let b = JournalId::from_bytes([2; 16]);
    let first = JournalInfo::try_new(
        a,
        Vec::new(),
        Offset::new(0),
        Offset::new(0),
        Seq::new(0),
        Seq::new(0),
        Vec::new(),
    )
    .unwrap();
    let second = JournalInfo::try_new(
        b,
        Vec::new(),
        Offset::new(0),
        Offset::new(0),
        Seq::new(0),
        Seq::new(0),
        Vec::new(),
    )
    .unwrap();
    let sorted = Reply::Journals(vec![first.clone(), second.clone()]);
    let decoded = decode_reply_frame(&frame_reply(&sorted)).unwrap().unwrap();
    assert_eq!(decoded, sorted);

    let unsorted = Reply::Journals(vec![second, first.clone()]);
    let mut wire = Vec::new();
    assert_eq!(
        encode_reply(&unsorted, &mut wire),
        Err(WireError::BadValue(0x15))
    );
    assert!(wire.is_empty());
    let duplicate = Reply::Journals(vec![first.clone(), first]);
    let mut wire = Vec::new();
    assert_eq!(
        encode_reply(&duplicate, &mut wire),
        Err(WireError::BadValue(0x15))
    );
    assert!(wire.is_empty());
}

#[test]
fn decode_rejects_unsorted_journals_and_processes() {
    let a = JournalId::from_bytes([1; 16]);
    let b = JournalId::from_bytes([2; 16]);
    let empty = |journal: JournalId| {
        let payload = Payload::new()
            .bytes(0x03, journal.as_bytes())
            .bytes(0x04, &[])
            .u64(0x0B, 0)
            .u64(0x0C, 0)
            .u64(0x19, 0)
            .u64(0x1A, 0);
        payload.into_bytes().unwrap()
    };
    let mut wire = Vec::new();
    Payload::new()
        .bytes(0x15, &empty(b))
        .bytes(0x15, &empty(a))
        .frame(0x8004, &mut wire)
        .unwrap();
    assert_eq!(decode_reply_frame(&wire), Err(WireError::BadValue(0x15)));

    let proc = |raw: u64| {
        Payload::new()
            .u64(0x0D, raw)
            .u32(0x0E, 100)
            .u64(0x17, 1)
            .bytes(0x1B, b"shell")
            .u16(0x09, 80)
            .u16(0x0A, 24)
            .into_bytes()
            .unwrap()
    };
    let journal = Payload::new()
        .bytes(0x03, a.as_bytes())
        .bytes(0x04, &[])
        .u64(0x0B, 0)
        .u64(0x0C, 0)
        .u64(0x19, 0)
        .u64(0x1A, 0)
        .bytes(0x16, &proc(2))
        .bytes(0x16, &proc(1))
        .into_bytes()
        .unwrap();
    let mut wire = Vec::new();
    Payload::new()
        .bytes(0x15, &journal)
        .frame(0x8004, &mut wire)
        .unwrap();
    assert_eq!(decode_reply_frame(&wire), Err(WireError::BadValue(0x16)));
}

#[test]
fn duplicate_non_repeated_tag_uses_last_copy() {
    let mut wire = Vec::new();
    Payload::new()
        .u16(0x01, 7)
        .u64(0x02, 9)
        .u16(0x01, 1)
        .u64(0x02, 0)
        .frame(0x0001, &mut wire)
        .unwrap();
    assert_eq!(
        decode_request_frame(&wire).unwrap(),
        Some(Request::Hello {
            version: 1,
            features: 0,
        })
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "single table of malformed request cases"
)]
fn malformed_requests_are_rejected() {
    let journal = support::journal(1);
    let mut missing = Vec::new();
    Payload::new().frame(0x0001, &mut missing).unwrap();
    assert_eq!(
        decode_request_frame(&missing),
        Err(WireError::MissingTag(0x01))
    );

    let mut bad_journal = Vec::new();
    Payload::new()
        .bytes(0x03, &[1; 15])
        .u64(0x0B, 0)
        .frame(0x0005, &mut bad_journal)
        .unwrap();
    assert_eq!(
        decode_request_frame(&bad_journal),
        Err(WireError::BadValue(0x03))
    );

    let mut zero_proc = Vec::new();
    Payload::new()
        .bytes(0x03, journal.as_bytes())
        .u64(0x0D, 0)
        .u64(0x17, 1)
        .bytes(0x0F, b"x")
        .frame(0x0008, &mut zero_proc)
        .unwrap();
    assert_eq!(
        decode_request_frame(&zero_proc),
        Err(WireError::BadValue(0x0D))
    );

    let mut bad_signal = Vec::new();
    Payload::new()
        .bytes(0x03, journal.as_bytes())
        .u64(0x0D, 1)
        .u64(0x17, 1)
        .i32(0x10, 0)
        .frame(0x000A, &mut bad_signal)
        .unwrap();
    assert_eq!(
        decode_request_frame(&bad_signal),
        Err(WireError::BadValue(0x10))
    );

    let mut bad_size = Vec::new();
    Payload::new()
        .bytes(0x03, journal.as_bytes())
        .u64(0x0D, 1)
        .u64(0x17, 1)
        .u16(0x09, 0)
        .u16(0x0A, 24)
        .frame(0x0009, &mut bad_size)
        .unwrap();
    assert_eq!(
        decode_request_frame(&bad_size),
        Err(WireError::BadValue(0x09))
    );

    let mut bad_mode = Vec::new();
    Payload::new()
        .bytes(0x03, journal.as_bytes())
        .bytes(0x1D, &[2])
        .frame(0x000C, &mut bad_mode)
        .unwrap();
    assert_eq!(
        decode_request_frame(&bad_mode),
        Err(WireError::BadValue(0x1D))
    );

    let mut bad_utf8 = Vec::new();
    Payload::new()
        .bytes(0x03, journal.as_bytes())
        .bytes(0x1B, &[0xFF])
        .bytes(0x06, b"sh")
        .bytes(0x08, b"/")
        .u16(0x09, 80)
        .u16(0x0A, 24)
        .u64(0x0D, 1)
        .u64(0x17, 1)
        .frame(0x0003, &mut bad_utf8)
        .unwrap();
    assert_eq!(
        decode_request_frame(&bad_utf8),
        Err(WireError::InvalidUtf8(0x1B))
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "single table of malformed reply cases"
)]
fn malformed_replies_are_rejected() {
    let journal = support::journal(1);
    let mut bad_code = Vec::new();
    Payload::new()
        .u16(0x13, 0)
        .bytes(0x14, b"x")
        .frame(0x8009, &mut bad_code)
        .unwrap();
    assert_eq!(
        decode_reply_frame(&bad_code),
        Err(WireError::BadValue(0x13))
    );

    let mut bad_exit = Vec::new();
    Payload::new()
        .bytes(0x03, journal.as_bytes())
        .u64(0x0B, 0)
        .u64(0x18, 0)
        .u64(0x0D, 1)
        .u64(0x17, 1)
        .bytes(0x11, &[2])
        .bytes(0x12, &[2, 0, 0, 0, 0])
        .frame(0x8005, &mut bad_exit)
        .unwrap();
    assert_eq!(
        decode_reply_frame(&bad_exit),
        Err(WireError::BadValue(0x12))
    );

    let mut bad_kind = Vec::new();
    Payload::new()
        .bytes(0x03, journal.as_bytes())
        .u64(0x0B, 0)
        .u64(0x18, 0)
        .u64(0x0D, 1)
        .u64(0x17, 1)
        .bytes(0x11, &[9])
        .frame(0x8005, &mut bad_kind)
        .unwrap();
    assert_eq!(
        decode_reply_frame(&bad_kind),
        Err(WireError::BadValue(0x11))
    );

    let mut missing_msg = Vec::new();
    Payload::new()
        .u16(0x13, 2)
        .frame(0x8009, &mut missing_msg)
        .unwrap();
    assert_eq!(
        decode_reply_frame(&missing_msg),
        Err(WireError::MissingTag(0x14))
    );

    let mut bad_template = Vec::new();
    Payload::new()
        .bytes(0x03, journal.as_bytes())
        .u64(0x0D, 1)
        .u64(0x17, 1)
        .u32(0x0E, 9)
        .bytes(0x1B, b"Bad")
        .frame(0x8003, &mut bad_template)
        .unwrap();
    assert_eq!(
        decode_reply_frame(&bad_template),
        Err(WireError::BadValue(0x1B))
    );
}

#[test]
fn value_types_enforce_pr_40_bounds() {
    assert_eq!(Size::try_new(0, 1), Err(WireError::BadValue(0x09)));
    assert_eq!(Size::try_new(1, 0), Err(WireError::BadValue(0x0A)));
    assert!(Size::try_new(MAX_PTY_COLS, 1).is_ok());
    assert!(Size::try_new(MAX_PTY_COLS.saturating_add(1), 1).is_err());
    assert_eq!(ProcId::try_new(0), Err(WireError::BadValue(0x0D)));
    assert_eq!(
        lattice_proc_ipc::ProcRef::try_new(1, 0),
        Err(WireError::BadValue(0x17))
    );
    let name = "a".repeat(MAX_SPAWN_NAME_BYTES);
    assert!(TemplateName::try_new(name).is_ok());
    assert!(TemplateName::try_new("A".to_owned()).is_err());
    assert_eq!(Signal::Term.signo(), 15);
    assert_eq!(Signal::from_signo(15), Some(Signal::Term));
    assert!(valid_signo(1));
    assert!(!valid_signo(0));
    assert!(!valid_signo(65));
    assert_eq!(CloseMode::from_raw(1), Some(CloseMode::Kill));
    assert_eq!(CloseMode::Close.raw(), 0);
    assert_eq!(ProcessError::LimitReached.code(), "limit_reached");
    assert_eq!(PROTOCOL_VERSION, 1);
    assert_eq!(SIGNAL_MIN, 1);
    assert_eq!(MAX_SPAWN_ARGS, 256);
    assert_eq!(MAX_SPAWN_ARG_BYTES, 4096);
    assert_eq!(PROC_JOURNAL_BUDGET_MAX, 268_435_456);
    assert_eq!(PROC_MIN_JOURNAL_BUDGET, 147_456);
    assert_eq!(PROC_SLOTS, 64);
    assert_eq!(
        postcard::to_allocvec(&ExitStatus::Code(1)).unwrap(),
        vec![0, 2]
    );
    assert_eq!(
        postcard::to_allocvec(&ExitStatus::Signal(9)).unwrap(),
        vec![1, 18]
    );
    assert_eq!(
        postcard::to_allocvec(&EntryKind::Exit {
            status: ExitStatus::Code(1)
        })
        .unwrap(),
        vec![1, 0, 2]
    );
    assert_ne!(ExitStatus::Code(1), ExitStatus::Signal(1));
}

#[test]
fn deserialization_enforces_invariant_bounds() {
    assert!(postcard::from_bytes::<ProcId>(&[0]).is_err());
    assert!(postcard::from_bytes::<lattice_proc_ipc::Epoch>(&[0]).is_err());
    assert!(postcard::from_bytes::<Size>(&[0, 0]).is_err());
    assert!(postcard::from_bytes::<lattice_proc_ipc::ProcRef>(&[0, 1]).is_err());
    assert!(postcard::from_bytes::<EntryKind>(&[2, 0, 0]).is_err());
    assert_eq!(
        postcard::from_bytes::<ProcId>(&[5]).unwrap(),
        support::proc_id(5)
    );
    assert_eq!(
        postcard::from_bytes::<Size>(&[80, 24]).unwrap(),
        support::size(80, 24)
    );
}

#[test]
fn hello_enforces_lp_18_version_and_features() {
    assert_eq!(validate_hello(1, 0), Ok(()));
    assert_eq!(validate_hello(2, 0), Err(WireError::BadValue(0x01)));
    assert_eq!(validate_hello(1, 1), Err(WireError::BadValue(0x02)));
    for (version, features, field) in [(2u16, 0u64, 0x01u16), (1, 1, 0x02)] {
        let request = Request::Hello { version, features };
        let mut wire = Vec::new();
        assert_eq!(
            encode_request(&request, &mut wire),
            Err(WireError::BadValue(field))
        );
        let mut raw = Vec::new();
        Payload::new()
            .u16(0x01, version)
            .u64(0x02, features)
            .frame(0x0001, &mut raw)
            .unwrap();
        assert_eq!(decode_request_frame(&raw), Err(WireError::BadValue(field)));
        let reply = Reply::Hello { version, features };
        let mut wire = Vec::new();
        assert_eq!(
            encode_reply(&reply, &mut wire),
            Err(WireError::BadValue(field))
        );
        let mut raw = Vec::new();
        Payload::new()
            .u16(0x01, version)
            .u64(0x02, features)
            .frame(0x8001, &mut raw)
            .unwrap();
        assert_eq!(decode_reply_frame(&raw), Err(WireError::BadValue(field)));
    }
}

#[test]
fn decode_rejects_journal_with_more_than_proc_slots_processes() {
    let a = JournalId::from_bytes([1; 16]);
    let mut journal = Payload::new()
        .bytes(0x03, a.as_bytes())
        .bytes(0x04, &[])
        .u64(0x0B, 0)
        .u64(0x0C, 0)
        .u64(0x19, 0)
        .u64(0x1A, 0);
    let limit = u64::try_from(PROC_SLOTS).unwrap() + 1;
    for raw in 1..=limit {
        let process = Payload::new()
            .u64(0x0D, raw)
            .u32(0x0E, 100)
            .u64(0x17, 1)
            .bytes(0x1B, b"shell")
            .u16(0x09, 80)
            .u16(0x0A, 24)
            .into_bytes()
            .unwrap();
        journal = journal.bytes(0x16, &process);
    }
    let mut wire = Vec::new();
    Payload::new()
        .bytes(0x15, &journal.into_bytes().unwrap())
        .frame(0x8004, &mut wire)
        .unwrap();
    assert_eq!(decode_reply_frame(&wire), Err(WireError::BadValue(0x16)));
}

#[test]
fn encoding_over_the_frame_limit_fails() {
    let request = Request::Input {
        journal: support::journal(1),
        proc: support::proc_id(1),
        epoch: support::epoch(1),
        bytes: vec![0u8; MAX_FRAME_LEN],
    };
    let mut wire = Vec::new();
    assert_eq!(encode_request(&request, &mut wire), Err(WireError::TooLong));
    assert!(wire.is_empty());
    let reply = Reply::Error {
        code: ErrorCode::Malformed,
        msg: "x".repeat(MAX_FRAME_LEN),
    };
    let mut wire = Vec::new();
    assert_eq!(encode_reply(&reply, &mut wire), Err(WireError::TooLong));
}
