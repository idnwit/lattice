//! Framing, handshake, journals, subscriptions, trimming, and fan-out
//! behavior of `docs/specs/operations/07-latticed-proc.md`.
#![cfg(target_os = "linux")]
#![expect(
    clippy::expect_used,
    clippy::too_many_lines,
    reason = "protocol integration test fails loudly with bounded waits"
)]

mod common;

use common::{
    Conn, TIMEOUT, entries_until_exit, entries_until_output, finish_journal, input_ack_and_output,
    jid, output_bytes, start_standard,
};
use lattice_proc_ipc::{
    CloseMode, EntryKind, ErrorCode, ExitStatus, JournalId, Offset, PROC_MIN_JOURNAL_BUDGET, Reply,
    Request,
};
use lattice_proc_wire::{Payload, encode_frame};
use std::io::Read as _;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

fn raw_hello(version: u16, features: u64) -> Vec<u8> {
    let mut out = Vec::new();
    Payload::new()
        .u16(0x01, version)
        .u64(0x02, features)
        .frame(0x0001, &mut out)
        .expect("hello frame fits");
    out
}

fn malformed_first(socket: &Path, bytes: &[u8], want_msg: &str) {
    let mut conn = Conn::new(UnixStream::connect(socket).expect("connect"));
    conn.write_raw(bytes);
    assert_eq!(
        conn.recv(),
        Reply::Error {
            code: ErrorCode::Malformed,
            msg: want_msg.to_owned()
        }
    );
    conn.expect_eof();
}

#[test]
fn hello_handshake_and_malformed_frames() {
    let (root, daemon, mut conn) = start_standard();
    assert!(!root.path().join("proc.sock").as_os_str().is_empty());
    malformed_first(&daemon.socket, &raw_hello(2, 0), "proc.bad_value");
    malformed_first(&daemon.socket, &raw_hello(1, 1), "proc.bad_value");
    malformed_first(
        &daemon.socket,
        &Conn::frame(&Request::List),
        "proc.bad_value",
    );
    let open_empty = [0, 0, 0, 0, 0, 2, 0, 0];
    let mut after_hello = Conn::new(UnixStream::connect(&daemon.socket).expect("connect"));
    after_hello.hello();
    after_hello.write_raw(&open_empty);
    assert_eq!(
        after_hello.recv(),
        Reply::Error {
            code: ErrorCode::Malformed,
            msg: "proc.missing_tag".to_owned()
        }
    );
    after_hello.expect_eof();

    let mut unknown = Vec::new();
    encode_frame(0x7777, 0, &[], &mut unknown).expect("frame");
    conn.write_raw(&unknown);
    assert_eq!(
        conn.recv(),
        Reply::Error {
            code: ErrorCode::Unsupported,
            msg: "proc.unsupported".to_owned()
        }
    );
    assert_eq!(conn.call(&Request::List), Reply::Journals(Vec::new()));
}

#[test]
fn open_validation_and_list_order() {
    let (_root, _daemon, mut conn) = start_standard();
    let first = jid(2);
    let opened = conn.call(&Request::Open {
        journal: first,
        meta: b"m2".to_vec(),
        budget: PROC_MIN_JOURNAL_BUDGET,
    });
    assert_eq!(
        opened,
        Reply::Opened {
            journal: first,
            start_off: Offset::new(0),
            end_off: Offset::new(0),
            start_seq: lattice_proc_ipc::Seq::new(0),
            next_seq: lattice_proc_ipc::Seq::new(0),
        }
    );
    assert_eq!(
        conn.call(&Request::Open {
            journal: first,
            meta: Vec::new(),
            budget: PROC_MIN_JOURNAL_BUDGET,
        }),
        Reply::Error {
            code: ErrorCode::JournalExists,
            msg: "proc.journal_exists".to_owned()
        }
    );
    let second = jid(1);
    assert!(matches!(conn.open_min(second), Reply::Opened { .. }));
    let Reply::Journals(list) = conn.call(&Request::List) else {
        panic!("expected Journals");
    };
    let ids: Vec<JournalId> = list.iter().map(|info| info.journal()).collect();
    assert_eq!(ids, [second, first]);
    assert_eq!(list[1].meta(), b"m2");
    assert!(list.iter().all(|info| info.processes().is_empty()));

    let tiny = conn.call(&Request::Open {
        journal: jid(3),
        meta: Vec::new(),
        budget: PROC_MIN_JOURNAL_BUDGET - 1,
    });
    assert_eq!(
        tiny,
        Reply::Error {
            code: ErrorCode::Malformed,
            msg: "proc.budget".to_owned()
        }
    );
    let big_meta = vec![b'x'; lattice_proc_ipc::PROC_MAX_META_BYTES + 1];
    let meta = conn.call(&Request::Open {
        journal: jid(3),
        meta: big_meta,
        budget: PROC_MIN_JOURNAL_BUDGET,
    });
    assert_eq!(
        meta,
        Reply::Error {
            code: ErrorCode::Malformed,
            msg: "proc.meta".to_owned()
        }
    );
}

#[test]
fn subscribe_replay_trim_gap_and_live_entries() {
    let (_root, _daemon, mut conn) = start_standard();
    let journal = jid(4);
    assert!(matches!(conn.open_min(journal), Reply::Opened { .. }));
    let spawned = conn.spawn_shell(
        journal,
        1,
        1,
        &["/bin/sh", "-c", "printf first; read line; printf second; read line; printf third; read line; exec sleep 30"],
        &[],
        "",
        80,
        24,
    );
    assert!(matches!(spawned, Reply::Spawned { .. }));
    common::send_subscribe(&mut conn, journal, 0);
    let entries = entries_until_output(&mut conn, b"first");
    assert!(
        entries
            .iter()
            .any(|reply| matches!(reply, Reply::Entry { seq, .. } if seq.raw() == 0))
    );

    let entries = input_ack_and_output(&mut conn, journal, 1, 1, b"go\n".to_vec(), b"second");
    let second_entry = entries
        .iter()
        .find(|reply| match reply {
            Reply::Entry {
                kind: EntryKind::Output { bytes },
                ..
            } => String::from_utf8_lossy(bytes).contains("second"),
            _ => false,
        })
        .expect("second entry");
    let second_offset = match second_entry {
        Reply::Entry { offset, .. } => *offset,
        _ => unreachable!(),
    };
    conn.send(&Request::Unsubscribe { journal });
    conn.send(&Request::Trim {
        journal,
        upto: second_offset,
    });
    let trimmed = loop {
        match conn.recv() {
            Reply::Entry { .. } => continue,
            reply => break reply,
        }
    };
    assert_eq!(
        trimmed,
        Reply::Trimmed {
            journal,
            start_off: second_offset
        }
    );

    common::send_subscribe(&mut conn, journal, 0);
    assert_eq!(
        conn.recv(),
        Reply::Gap {
            journal,
            new_start: second_offset
        }
    );
    let replayed = conn.recv();
    match replayed {
        Reply::Entry { offset, kind, .. } => {
            assert_eq!(offset, second_offset);
            assert!(matches!(kind, EntryKind::Output { .. }));
        }
        other => panic!("unexpected replay reply {other:?}"),
    }

    // Trim beyond end clamps, and the live stream continues after the gap.
    let info = match conn.call(&Request::List) {
        Reply::Journals(list) => list
            .into_iter()
            .find(|info| info.journal() == journal)
            .expect("journal"),
        other => panic!("unexpected list reply {other:?}"),
    };
    conn.send(&Request::Unsubscribe { journal });
    conn.send(&Request::Trim {
        journal,
        upto: Offset::new(u64::MAX),
    });
    let trimmed = loop {
        match conn.recv() {
            Reply::Entry { .. } => continue,
            reply => break reply,
        }
    };
    let current_end = match &trimmed {
        Reply::Trimmed { start_off, .. } => *start_off,
        other => panic!("unexpected trim reply {other:?}"),
    };
    assert!(current_end >= info.end_off());
    common::send_subscribe(&mut conn, journal, 0);
    assert!(matches!(
        conn.recv(),
        Reply::Gap { journal: got, new_start } if got == journal && new_start == current_end
    ));
    assert!(
        output_bytes(&input_ack_and_output(
            &mut conn,
            journal,
            1,
            1,
            b"end\n".to_vec(),
            b"third",
        ))
        .contains(&b't')
    );
    conn.send(&Request::Unsubscribe { journal });
    finish_journal(&mut conn, journal);
}

#[test]
fn unsubscribe_stops_streaming() {
    let (_root, _daemon, mut conn) = start_standard();
    let journal = jid(5);
    assert!(matches!(conn.open_min(journal), Reply::Opened { .. }));
    let spawned = conn.spawn_shell(
        journal,
        1,
        1,
        &["/bin/sh", "-c", "read line; printf later"],
        &[],
        "",
        80,
        24,
    );
    assert!(matches!(spawned, Reply::Spawned { .. }));
    conn.send(&Request::Subscribe {
        journal,
        from_off: Offset::new(0),
    });
    conn.send(&Request::Unsubscribe { journal });
    conn.send(&Request::Wait { journal });
    conn.send(&Request::Input {
        journal,
        proc: lattice_proc_ipc::ProcId::try_new(1).expect("proc"),
        epoch: lattice_proc_ipc::Epoch::try_new(1).expect("epoch"),
        bytes: b"go\n".to_vec(),
    });
    let mut saw_ack = false;
    let mut saw_waited = false;
    while !(saw_ack && saw_waited) {
        match conn.recv() {
            Reply::InputAck { .. } => saw_ack = true,
            Reply::Waited { journal: got } => {
                assert_eq!(got, journal);
                saw_waited = true;
            }
            other => panic!("unexpected reply after Unsubscribe: {other:?}"),
        }
    }
    assert_eq!(
        conn.call(&Request::Drop { journal }),
        Reply::Dropped { journal }
    );
}

#[test]
fn trim_validation_and_missing_journal_errors() {
    let (_root, _daemon, mut conn) = start_standard();
    assert_eq!(
        conn.call(&Request::Subscribe {
            journal: jid(9),
            from_off: Offset::new(0),
        }),
        Reply::Error {
            code: ErrorCode::NoSuchJournal,
            msg: "proc.no_such_journal".to_owned()
        }
    );
    assert_eq!(
        conn.call(&Request::Trim {
            journal: jid(9),
            upto: Offset::new(0)
        }),
        Reply::Error {
            code: ErrorCode::NoSuchJournal,
            msg: "proc.no_such_journal".to_owned()
        }
    );
    assert_eq!(
        conn.call(&Request::Drop { journal: jid(9) }),
        Reply::Error {
            code: ErrorCode::NoSuchJournal,
            msg: "proc.no_such_journal".to_owned()
        }
    );
    assert_eq!(
        conn.call(&Request::Wait { journal: jid(9) }),
        Reply::Error {
            code: ErrorCode::NoSuchJournal,
            msg: "proc.no_such_journal".to_owned()
        }
    );
    let journal = jid(6);
    assert!(matches!(conn.open_min(journal), Reply::Opened { .. }));
    assert_eq!(
        conn.call(&Request::Trim {
            journal,
            upto: Offset::new(42)
        }),
        Reply::Trimmed {
            journal,
            start_off: Offset::new(0)
        }
    );
    assert_eq!(
        conn.call(&Request::Wait { journal }),
        Reply::Waited { journal }
    );
    assert_eq!(
        conn.call(&Request::Close {
            journal,
            mode: CloseMode::Close
        }),
        Reply::Closed { journal }
    );
    assert_eq!(
        conn.call(&Request::Drop { journal }),
        Reply::Dropped { journal }
    );
}

#[test]
fn multi_client_fanout_and_reconnect_replay() {
    let (_root, daemon, mut first) = start_standard();
    let journal = jid(7);
    assert!(matches!(first.open_min(journal), Reply::Opened { .. }));
    assert!(matches!(
        first.spawn_shell(journal, 1, 1, &["/bin/cat"], &[], "", 80, 24),
        Reply::Spawned { .. }
    ));
    let mut second = Conn::new(UnixStream::connect(&daemon.socket).expect("connect"));
    second.hello();
    common::send_subscribe(&mut first, journal, 0);
    common::send_subscribe(&mut second, journal, 0);
    let first_entries =
        input_ack_and_output(&mut first, journal, 1, 1, b"multi\n".to_vec(), b"multi");
    assert!(
        first_entries
            .iter()
            .any(|reply| matches!(reply, Reply::Entry { .. }))
    );
    let second_entries = entries_until_output(&mut second, b"multi");
    assert!(!output_bytes(&second_entries).is_empty());
    drop(second);

    input_ack_and_output(&mut first, journal, 1, 1, b"after\n".to_vec(), b"after");
    let mut third = Conn::new(UnixStream::connect(&daemon.socket).expect("connect"));
    third.hello();
    common::send_subscribe(&mut third, journal, 0);
    let entries = entries_until_output(&mut third, b"after");
    let bytes = output_bytes(&entries);
    assert!(String::from_utf8_lossy(&bytes).contains("multi"));
    assert!(String::from_utf8_lossy(&bytes).contains("after"));
    first.send(&Request::Unsubscribe { journal });
    finish_journal(&mut first, journal);
}

#[test]
fn slow_subscriber_pauses_and_receives_gap() {
    let (_root, daemon, mut fast) = start_standard();
    let journal = jid(8);
    assert!(matches!(fast.open_min(journal), Reply::Opened { .. }));
    let spawned = fast.spawn_shell(
        journal,
        1,
        1,
        &[
            "/bin/sh",
            "-c",
            "dd if=/dev/zero bs=1024 count=2048 2>/dev/null | tr '\\0' a",
        ],
        &[],
        "",
        80,
        24,
    );
    assert!(matches!(spawned, Reply::Spawned { .. }));
    let mut slow = Conn::new(UnixStream::connect(&daemon.socket).expect("connect"));
    slow.hello();
    common::send_subscribe(&mut fast, journal, 0);
    common::send_subscribe(&mut slow, journal, 0);
    let (entries, status) = entries_until_exit(&mut fast);
    assert_eq!(status, ExitStatus::Code(0));
    let bytes = output_bytes(&entries);
    assert!(bytes.len() >= 2_000_000, "fast output len={}", bytes.len());

    let mut saw_gap = false;
    let mut new_start = 0;
    loop {
        match slow.recv() {
            Reply::Gap {
                journal: got,
                new_start: start,
            } => {
                assert_eq!(got, journal);
                saw_gap = true;
                new_start = start.raw();
            }
            Reply::Entry { offset, kind, .. } => {
                if saw_gap {
                    assert!(
                        offset.raw() >= new_start,
                        "offset={offset:?} gap={new_start}"
                    );
                }
                if let EntryKind::Exit { status } = kind {
                    assert_eq!(status, ExitStatus::Code(0));
                    break;
                }
            }
            other => panic!("unexpected slow subscriber reply {other:?}"),
        }
    }
    assert!(saw_gap, "slow subscriber must receive a Gap after eviction");
    finish_journal(&mut fast, journal);
}

#[test]
fn unread_replies_past_threshold_disconnect_client() {
    let (_root, daemon, mut main) = start_standard();
    let journal = jid(10);
    let meta = vec![b'm'; lattice_proc_ipc::PROC_MAX_META_BYTES];
    assert!(matches!(
        main.call(&Request::Open {
            journal,
            meta,
            budget: PROC_MIN_JOURNAL_BUDGET,
        }),
        Reply::Opened { .. }
    ));
    let mut loud = Conn::new(UnixStream::connect(&daemon.socket).expect("connect"));
    loud.hello();
    let request = Conn::frame(&Request::List);
    let mut batch = Vec::new();
    for _ in 0..90 {
        batch.extend_from_slice(&request);
    }
    loud.write_raw(&batch);
    loud.sock
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let deadline = Instant::now() + TIMEOUT;
    let mut buf = [0_u8; 8192];
    loop {
        match loud.sock.read(&mut buf) {
            Ok(0) => break,
            Ok(_) => {}
            Err(error) => panic!("expected EOF from over-reply client: {error}"),
        }
        assert!(Instant::now() < deadline, "client was not disconnected");
    }
    assert!(matches!(main.call(&Request::List), Reply::Journals(list) if list.len() == 1));
    assert_eq!(
        main.call(&Request::Drop { journal }),
        Reply::Dropped { journal }
    );
}
