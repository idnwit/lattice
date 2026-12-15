//! Protocol client tests against a bounded local fake daemon.
#![expect(
    clippy::expect_used,
    clippy::too_many_lines,
    reason = "test harness failures are explicit test failures"
)]

use std::io::{Read as _, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use lattice_proc_client::{ClientError, ProcClient};
use lattice_proc_ipc::{
    CloseMode, Epoch, ErrorCode, ExitStatus, JournalId, Offset, PROC_MIN_JOURNAL_BUDGET, ProcId,
    Reply, Request, Seq, Size, SpawnSpec, decode_request, encode_reply,
};
use lattice_proc_wire::{FrameDecoder, Payload};

type Handler = Box<dyn FnOnce(UnixStream) + Send>;

fn server(handler: Handler) -> (tempfile::TempDir, PathBuf, JoinHandle<()>) {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("proc.sock");
    let listener = UnixListener::bind(&path).expect("bind");
    let join = thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept");
        handler(stream);
    });
    (dir, path, join)
}

fn read_request(stream: &mut UnixStream, decoder: &mut FrameDecoder) -> Request {
    let mut buf = [0_u8; 4096];
    loop {
        if let Some(frame) = decoder.next_frame().expect("frame") {
            return decode_request(&frame)
                .expect("request decode")
                .expect("known request");
        }
        let n = stream.read(&mut buf).expect("read");
        assert!(n > 0, "client closed");
        decoder.push(&buf[..n]);
    }
}

fn send_reply(stream: &mut UnixStream, reply: &Reply) {
    let mut wire = Vec::new();
    encode_reply(reply, &mut wire).expect("encode reply");
    stream.write_all(&wire).expect("write reply");
}

fn hello(stream: &mut UnixStream) -> FrameDecoder {
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let mut decoder = FrameDecoder::new();
    let request = read_request(stream, &mut decoder);
    assert!(matches!(
        request,
        Request::Hello {
            version: 1,
            features: 0
        }
    ));
    send_reply(
        stream,
        &Reply::Hello {
            version: 1,
            features: 0,
        },
    );
    decoder
}

fn jid(byte: u8) -> JournalId {
    JournalId::from_bytes([byte; 16])
}

#[test]
fn handshake_list_and_daemon_error_mapping() {
    let (_dir, path, join) = server(Box::new(|mut stream| {
        let mut decoder = hello(&mut stream);
        assert_eq!(read_request(&mut stream, &mut decoder), Request::List);
        send_reply(&mut stream, &Reply::Journals(Vec::new()));
        assert!(matches!(
            read_request(&mut stream, &mut decoder),
            Request::Open { .. }
        ));
        send_reply(
            &mut stream,
            &Reply::Error {
                code: ErrorCode::JournalExists,
                msg: "proc.journal_exists".to_owned(),
            },
        );
    }));
    let mut client = ProcClient::connect(&path).expect("connect");
    assert!(client.list().expect("list").is_empty());
    let error = client
        .open(jid(1), b"m", PROC_MIN_JOURNAL_BUDGET)
        .expect_err("duplicate journal");
    match error {
        ClientError::Daemon { code, msg } => {
            assert_eq!(code, ErrorCode::JournalExists);
            assert_eq!(msg, "proc.journal_exists");
        }
        other => panic!("unexpected {other:?}"),
    }
    join.join().expect("server");
}

#[test]
fn invalid_handshake_echo_is_refused() {
    let (_dir, path, join) = server(Box::new(|mut stream| {
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        let mut decoder = FrameDecoder::new();
        let _ = read_request(&mut stream, &mut decoder);
        let mut wire = Vec::new();
        Payload::new()
            .u16(0x01, 2)
            .u64(0x02, 0)
            .frame(0x8001, &mut wire)
            .expect("frame");
        stream.write_all(&wire).expect("write");
    }));
    let Err(error) = ProcClient::connect(&path) else {
        panic!("handshake must fail")
    };
    assert_eq!(error.code(), "proc_client.handshake");
    join.join().expect("server");
}

#[test]
fn spawn_input_resize_signal_drop_close_and_wait_helpers() {
    let journal = jid(7);
    let spawned_spec = SpawnSpec::try_new(
        journal,
        "shell".to_owned(),
        vec!["/bin/sh".to_owned()],
        vec!["TERM=xterm".to_owned()],
        "/tmp".to_owned(),
        80,
        24,
        ProcId::try_new(1).expect("proc"),
        Epoch::try_new(1).expect("epoch"),
    )
    .expect("spec");
    let expected = spawned_spec.clone();
    let server_spec = expected.clone();
    let (_dir, path, join) = server(Box::new(move |mut stream| {
        let mut decoder = hello(&mut stream);
        assert!(matches!(
            read_request(&mut stream, &mut decoder),
            Request::Open { .. }
        ));
        send_reply(
            &mut stream,
            &Reply::Opened {
                journal,
                start_off: Offset::new(0),
                end_off: Offset::new(0),
                start_seq: Seq::new(0),
                next_seq: Seq::new(0),
            },
        );
        let spawn = read_request(&mut stream, &mut decoder);
        assert_eq!(spawn, Request::Spawn(server_spec.clone()));
        send_reply(
            &mut stream,
            &Reply::Spawned {
                journal,
                proc: server_spec.proc(),
                epoch: server_spec.epoch(),
                pid: 4242,
                template: lattice_proc_ipc::TemplateName::try_new("shell".to_owned())
                    .expect("template"),
            },
        );
        assert!(matches!(
            read_request(&mut stream, &mut decoder),
            Request::Input { .. }
        ));
        send_reply(
            &mut stream,
            &Reply::InputAck {
                journal,
                proc: server_spec.proc(),
                epoch: server_spec.epoch(),
            },
        );
        assert!(matches!(
            read_request(&mut stream, &mut decoder),
            Request::Resize { .. }
        ));
        assert_eq!(read_request(&mut stream, &mut decoder), Request::List);
        send_reply(&mut stream, &Reply::Journals(Vec::new()));
        assert!(matches!(
            read_request(&mut stream, &mut decoder),
            Request::Signal { .. }
        ));
        assert_eq!(read_request(&mut stream, &mut decoder), Request::List);
        send_reply(&mut stream, &Reply::Journals(Vec::new()));
        assert_eq!(
            read_request(&mut stream, &mut decoder),
            Request::Trim {
                journal,
                upto: Offset::new(9)
            }
        );
        send_reply(
            &mut stream,
            &Reply::Trimmed {
                journal,
                start_off: Offset::new(9),
            },
        );
        assert_eq!(
            read_request(&mut stream, &mut decoder),
            Request::Drop { journal }
        );
        send_reply(&mut stream, &Reply::Dropped { journal });
        assert_eq!(
            read_request(&mut stream, &mut decoder),
            Request::Close {
                journal,
                mode: CloseMode::Close
            }
        );
        send_reply(&mut stream, &Reply::Closed { journal });
        assert_eq!(
            read_request(&mut stream, &mut decoder),
            Request::Wait { journal }
        );
        send_reply(&mut stream, &Reply::Waited { journal });
    }));
    let mut client = ProcClient::connect(&path).expect("connect");
    let opened = client
        .open(journal, b"", PROC_MIN_JOURNAL_BUDGET)
        .expect("open");
    assert_eq!(opened.journal, journal);
    let spawned = client.spawn(&spawned_spec).expect("spawn");
    assert_eq!(spawned.pid, 4242);
    client
        .input(journal, expected.proc(), expected.epoch(), b"hi")
        .expect("input");
    client
        .resize(
            journal,
            expected.proc(),
            expected.epoch(),
            Size::try_new(100, 30).expect("size"),
        )
        .expect("resize");
    client
        .signal(journal, expected.proc(), expected.epoch(), 1)
        .expect("signal");
    assert_eq!(
        client.trim(journal, Offset::new(9)).expect("trim"),
        Offset::new(9)
    );
    client.drop_journal(journal).expect("drop");
    client.close(journal, CloseMode::Close).expect("close");
    client.wait(journal).expect("wait");
    join.join().expect("server");
}

#[test]
fn resize_probe_surfaces_preceding_daemon_error() {
    let (_dir, path, join) = server(Box::new(|mut stream| {
        let mut decoder = hello(&mut stream);
        assert!(matches!(
            read_request(&mut stream, &mut decoder),
            Request::Resize { .. }
        ));
        assert_eq!(read_request(&mut stream, &mut decoder), Request::List);
        send_reply(
            &mut stream,
            &Reply::Error {
                code: ErrorCode::NoSuchProc,
                msg: "proc.no_such_proc".to_owned(),
            },
        );
        send_reply(&mut stream, &Reply::Journals(Vec::new()));
        assert_eq!(read_request(&mut stream, &mut decoder), Request::List);
        send_reply(&mut stream, &Reply::Journals(Vec::new()));
    }));
    let mut client = ProcClient::connect(&path).expect("connect");
    let error = client
        .resize(
            jid(1),
            ProcId::try_new(1).expect("proc"),
            Epoch::try_new(1).expect("epoch"),
            Size::try_new(80, 24).expect("size"),
        )
        .expect_err("resize error");
    assert_eq!(error.code(), "proc_client.daemon");
    assert!(client.list().expect("stream stays ordered").is_empty());
    join.join().expect("server");
}

#[test]
fn subscription_polls_entries_and_gap_without_blocking() {
    let journal = jid(3);
    let (_dir, path, join) = server(Box::new(move |mut stream| {
        let mut decoder = hello(&mut stream);
        assert_eq!(
            read_request(&mut stream, &mut decoder),
            Request::Subscribe {
                journal,
                from_off: Offset::new(0)
            }
        );
        send_reply(
            &mut stream,
            &Reply::Gap {
                journal,
                new_start: Offset::new(10),
            },
        );
        send_reply(
            &mut stream,
            &Reply::Entry {
                journal,
                offset: Offset::new(10),
                seq: Seq::new(5),
                proc: ProcId::try_new(1).expect("proc"),
                epoch: Epoch::try_new(2).expect("epoch"),
                kind: lattice_proc_ipc::EntryKind::Output {
                    bytes: b"hello".to_vec(),
                },
            },
        );
        send_reply(
            &mut stream,
            &Reply::Entry {
                journal,
                offset: Offset::new(20),
                seq: Seq::new(6),
                proc: ProcId::try_new(1).expect("proc"),
                epoch: Epoch::try_new(2).expect("epoch"),
                kind: lattice_proc_ipc::EntryKind::Exit {
                    status: ExitStatus::Code(0),
                },
            },
        );
        let mut buf = [0_u8; 16];
        assert!(stream.read(&mut buf).is_ok(), "case=read-to-eof");
    }));
    let mut client = ProcClient::connect(&path).expect("connect");
    client
        .subscribe(journal, Offset::new(0))
        .expect("subscribe");
    let mut events = Vec::new();
    for _ in 0..50 {
        events.extend(client.poll_events(8).expect("poll"));
        if events.len() == 3 {
            break;
        }
        let _ = client
            .wait_readable(Duration::from_millis(50))
            .expect("wait");
    }
    assert_eq!(events.len(), 3, "events={events:?}");
    assert!(matches!(events[0], Reply::Gap { .. }));
    assert!(matches!(events[1], Reply::Entry { .. }));
    assert!(matches!(events[2], Reply::Entry { .. }));
    drop(client);
    join.join().expect("server");
}

#[test]
fn malformed_subscription_frame_is_a_protocol_error() {
    let journal = jid(4);
    let (_dir, path, join) = server(Box::new(move |mut stream| {
        let mut decoder = hello(&mut stream);
        assert_eq!(
            read_request(&mut stream, &mut decoder),
            Request::Subscribe {
                journal,
                from_off: Offset::new(0)
            }
        );
        let mut wire = Vec::new();
        Payload::new()
            .u16(0x03, 1)
            .frame(0x8005, &mut wire)
            .expect("frame");
        stream.write_all(&wire).expect("write");
    }));
    let mut client = ProcClient::connect(&path).expect("connect");
    client
        .subscribe(journal, Offset::new(0))
        .expect("subscribe");
    let mut error = None;
    for _ in 0..50 {
        match client.poll_events(8) {
            Ok(_) => {
                let _ = client
                    .wait_readable(Duration::from_millis(50))
                    .expect("wait");
            }
            Err(err) => {
                error = Some(err);
                break;
            }
        }
    }
    assert_eq!(error.map(|e| e.code()), Some("proc_client.protocol"));
    join.join().expect("server");
}

#[test]
fn buffered_events_survive_reply_reads_and_replay_before_blocking() {
    let journal = jid(9);
    let (_dir, path, join) = server(Box::new(move |mut stream| {
        let mut decoder = hello(&mut stream);
        assert_eq!(
            read_request(&mut stream, &mut decoder),
            Request::Subscribe {
                journal,
                from_off: Offset::new(0)
            }
        );
        send_reply(
            &mut stream,
            &Reply::Entry {
                journal,
                offset: Offset::new(5),
                seq: Seq::new(1),
                proc: ProcId::try_new(1).expect("proc"),
                epoch: Epoch::try_new(1).expect("epoch"),
                kind: lattice_proc_ipc::EntryKind::Output {
                    bytes: b"queued".to_vec(),
                },
            },
        );
        assert_eq!(read_request(&mut stream, &mut decoder), Request::List);
        send_reply(&mut stream, &Reply::Journals(Vec::new()));
    }));
    let mut client = ProcClient::connect(&path).expect("connect");
    client
        .subscribe(journal, Offset::new(0))
        .expect("subscribe");
    assert!(client.list().expect("list").is_empty());
    let first = client.next_event_blocking().expect("buffered event");
    assert!(matches!(first, Reply::Entry { seq, .. } if seq.raw() == 1));
    join.join().expect("server");
}

#[test]
fn poll_events_restores_drained_events_when_a_later_frame_is_malformed() {
    let journal = jid(10);
    let (_dir, path, join) = server(Box::new(move |mut stream| {
        let mut decoder = hello(&mut stream);
        assert_eq!(
            read_request(&mut stream, &mut decoder),
            Request::Subscribe {
                journal,
                from_off: Offset::new(0)
            }
        );
        send_reply(
            &mut stream,
            &Reply::Entry {
                journal,
                offset: Offset::new(0),
                seq: Seq::new(0),
                proc: ProcId::try_new(1).expect("proc"),
                epoch: Epoch::try_new(1).expect("epoch"),
                kind: lattice_proc_ipc::EntryKind::Output {
                    bytes: b"kept".to_vec(),
                },
            },
        );
        let mut wire = Vec::new();
        Payload::new()
            .u16(0x03, 1)
            .frame(0x8005, &mut wire)
            .expect("frame");
        stream.write_all(&wire).expect("write malformed");
        thread::sleep(Duration::from_millis(100));
    }));
    let mut client = ProcClient::connect(&path).expect("connect");
    client
        .subscribe(journal, Offset::new(0))
        .expect("subscribe");
    let mut error = None;
    let mut kept = Vec::new();
    for _ in 0..50 {
        match client.poll_events(4) {
            Ok(events) => {
                kept.extend(events);
                let _ready = client
                    .wait_readable(Duration::from_millis(10))
                    .expect("wait");
            }
            Err(err) => {
                error = Some(err);
                break;
            }
        }
    }
    assert_eq!(error.map(|e| e.code()), Some("proc_client.protocol"));
    if let Ok(restored) = client.poll_events(4) {
        kept.extend(restored);
    }
    assert_eq!(kept.len(), 1, "case=entry-survives-error");
    assert!(matches!(&kept[0], Reply::Entry { seq, .. } if seq.raw() == 0));
    join.join().expect("server");
}

#[test]
fn waiting_reply_overflow_marks_connection_desynced() {
    let (_dir, path, join) = server(Box::new(|mut stream| {
        let mut decoder = hello(&mut stream);
        assert_eq!(read_request(&mut stream, &mut decoder), Request::List);
        let journal = jid(11);
        for seq in 0..80_u64 {
            send_reply(
                &mut stream,
                &Reply::Entry {
                    journal,
                    offset: Offset::new(seq),
                    seq: Seq::new(seq),
                    proc: ProcId::try_new(1).expect("proc"),
                    epoch: Epoch::try_new(1).expect("epoch"),
                    kind: lattice_proc_ipc::EntryKind::Output {
                        bytes: vec![b'x'; 8],
                    },
                },
            );
        }
        send_reply(&mut stream, &Reply::Journals(Vec::new()));
    }));
    let mut client = ProcClient::connect(&path).expect("connect");
    let error = client.list().expect_err("event buffer overflow");
    assert_eq!(error.code(), "proc_client.event_buffer_full");
    let events = client.poll_events(64).expect("buffered events drained");
    assert_eq!(events.len(), 64, "case=drained-buffer");
    join.join().expect("server");
}
