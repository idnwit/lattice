#![allow(
    clippy::expect_used,
    reason = "fixture helpers construct values valid by construction"
)]

use lattice_proc_ipc::{
    CloseMode, EntryKind, Epoch, ErrorCode, ExitStatus, JournalId, JournalInfo, Offset, ProcId,
    ProcessInfo, Reply, Request, Seq, Size, SpawnSpec, TemplateName,
};

pub(crate) fn journal(byte: u8) -> JournalId {
    JournalId::from_bytes([byte; 16])
}

pub(crate) fn proc_id(raw: u64) -> ProcId {
    ProcId::try_new(raw).expect("nonzero proc id")
}

pub(crate) fn epoch(raw: u64) -> Epoch {
    Epoch::try_new(raw).expect("nonzero epoch")
}

pub(crate) fn size(cols: u16, rows: u16) -> Size {
    Size::try_new(cols, rows).expect("valid size")
}

pub(crate) fn template(name: &str) -> TemplateName {
    TemplateName::try_new(name.to_owned()).expect("valid template name")
}

pub(crate) fn spawn() -> SpawnSpec {
    SpawnSpec::try_new(
        journal(0x07),
        "shell".to_owned(),
        vec!["/bin/sh".to_owned(), "-l".to_owned()],
        vec![
            "COLORTERM=truecolor".to_owned(),
            "LANG=C.UTF-8".to_owned(),
            "TERM=xterm-256color".to_owned(),
        ],
        "/home/u".to_owned(),
        80,
        24,
        proc_id(1),
        epoch(1),
    )
    .expect("valid spawn spec")
}

#[expect(
    clippy::too_many_lines,
    reason = "flat table of the v1 request fixtures mirrors the spec message table"
)]
pub(crate) fn requests() -> Vec<(&'static str, Request)> {
    vec![
        (
            "hello_request",
            Request::Hello {
                version: 1,
                features: 0,
            },
        ),
        (
            "open_request",
            Request::Open {
                journal: journal(0x07),
                meta: b"meta".to_vec(),
                budget: 16_777_216,
            },
        ),
        ("spawn_request", Request::Spawn(spawn())),
        ("list_request", Request::List),
        (
            "subscribe_request",
            Request::Subscribe {
                journal: journal(0x07),
                from_off: Offset::new(42),
            },
        ),
        (
            "unsubscribe_request",
            Request::Unsubscribe {
                journal: journal(0x07),
            },
        ),
        (
            "trim_request",
            Request::Trim {
                journal: journal(0x07),
                upto: Offset::new(4096),
            },
        ),
        (
            "input_request",
            Request::Input {
                journal: journal(0x07),
                proc: proc_id(1),
                epoch: epoch(1),
                bytes: b"ls\r".to_vec(),
            },
        ),
        (
            "resize_request",
            Request::Resize {
                journal: journal(0x07),
                proc: proc_id(1),
                epoch: epoch(1),
                size: size(120, 40),
            },
        ),
        (
            "signal_request",
            Request::Signal {
                journal: journal(0x07),
                proc: proc_id(1),
                epoch: epoch(1),
                signo: 15,
            },
        ),
        (
            "drop_request",
            Request::Drop {
                journal: journal(0x07),
            },
        ),
        (
            "close_request",
            Request::Close {
                journal: journal(0x07),
                mode: CloseMode::Close,
            },
        ),
        (
            "close_kill_request",
            Request::Close {
                journal: journal(0x07),
                mode: CloseMode::Kill,
            },
        ),
        (
            "wait_request",
            Request::Wait {
                journal: journal(0x07),
            },
        ),
    ]
}

#[expect(
    clippy::too_many_lines,
    reason = "flat table of the v1 reply fixtures mirrors the spec message table"
)]
pub(crate) fn replies() -> Vec<(&'static str, Reply)> {
    let live = ProcessInfo::new(
        proc_id(1),
        epoch(1),
        template("shell"),
        100,
        size(80, 24),
        None,
    );
    let exited = ProcessInfo::new(
        proc_id(2),
        epoch(2),
        template("shell"),
        101,
        size(120, 40),
        Some(ExitStatus::Signal(9)),
    );
    let journal_a = JournalInfo::try_new(
        journal(0x01),
        b"meta".to_vec(),
        Offset::new(0),
        Offset::new(128),
        Seq::new(0),
        Seq::new(4),
        vec![live, exited],
    )
    .expect("sorted journal info");
    let journal_b = JournalInfo::try_new(
        journal(0x02),
        Vec::new(),
        Offset::new(0),
        Offset::new(0),
        Seq::new(0),
        Seq::new(0),
        Vec::new(),
    )
    .expect("empty journal info");
    vec![
        (
            "hello_reply",
            Reply::Hello {
                version: 1,
                features: 0,
            },
        ),
        (
            "opened_reply",
            Reply::Opened {
                journal: journal(0x07),
                start_off: Offset::new(0),
                end_off: Offset::new(0),
                start_seq: Seq::new(0),
                next_seq: Seq::new(0),
            },
        ),
        (
            "spawned_reply",
            Reply::Spawned {
                journal: journal(0x07),
                proc: proc_id(2),
                epoch: epoch(3),
                pid: 4242,
                template: template("shell"),
            },
        ),
        (
            "journals_reply",
            Reply::Journals(vec![journal_a, journal_b]),
        ),
        (
            "entry_out_reply",
            Reply::Entry {
                journal: journal(0x07),
                offset: Offset::new(0),
                seq: Seq::new(3),
                proc: proc_id(1),
                epoch: epoch(1),
                kind: EntryKind::Output {
                    bytes: b"hello\r\n".to_vec(),
                },
            },
        ),
        (
            "entry_exit_reply",
            Reply::Entry {
                journal: journal(0x07),
                offset: Offset::new(9),
                seq: Seq::new(4),
                proc: proc_id(1),
                epoch: epoch(1),
                kind: EntryKind::Exit {
                    status: ExitStatus::Code(3),
                },
            },
        ),
        (
            "entry_resize_reply",
            Reply::Entry {
                journal: journal(0x07),
                offset: Offset::new(15),
                seq: Seq::new(5),
                proc: proc_id(1),
                epoch: epoch(1),
                kind: EntryKind::Resize {
                    size: size(120, 40),
                },
            },
        ),
        (
            "gap_reply",
            Reply::Gap {
                journal: journal(0x07),
                new_start: Offset::new(4096),
            },
        ),
        (
            "trimmed_reply",
            Reply::Trimmed {
                journal: journal(0x07),
                start_off: Offset::new(1024),
            },
        ),
        (
            "dropped_reply",
            Reply::Dropped {
                journal: journal(0x07),
            },
        ),
        (
            "closed_reply",
            Reply::Closed {
                journal: journal(0x07),
            },
        ),
        (
            "waited_reply",
            Reply::Waited {
                journal: journal(0x07),
            },
        ),
        (
            "input_ack_reply",
            Reply::InputAck {
                journal: journal(0x07),
                proc: proc_id(1),
                epoch: epoch(1),
            },
        ),
        (
            "error_reply",
            Reply::Error {
                code: ErrorCode::Busy,
                msg: "proc.busy".to_owned(),
            },
        ),
    ]
}
