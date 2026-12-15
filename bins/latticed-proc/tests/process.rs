//! PTY lifecycle, input, resize, signal, environment sanitization, and
//! close/wait/drop behavior of `docs/specs/operations/07-latticed-proc.md`.
#![cfg(target_os = "linux")]
#![expect(
    clippy::too_many_lines,
    reason = "process lifecycle integration test fails loudly"
)]

mod common;

use common::{
    entries_until_exit, entries_until_output, finish_journal, input_ack_and_output, jid,
    output_bytes, send_subscribe, spawn_spec, start_standard,
};
use lattice_proc_ipc::{CloseMode, Epoch, ErrorCode, ExitStatus, ProcId, Reply, Request, Size};

#[test]
fn spawn_output_exit_drain_and_exit_status() {
    let (_root, _daemon, mut conn) = start_standard();
    let journal = jid(20);
    assert!(matches!(conn.open_min(journal), Reply::Opened { .. }));
    let spawned = conn.spawn_shell(
        journal,
        1,
        1,
        &["/bin/sh", "-c", "printf 'hello-out'; exit 7"],
        &["SHELL=/bin/sh", "TERM=xterm-256color"],
        "",
        80,
        24,
    );
    assert!(matches!(spawned, Reply::Spawned { .. }));
    send_subscribe(&mut conn, journal, 0);
    let (entries, status) = entries_until_exit(&mut conn);
    let bytes = output_bytes(&entries);
    assert!(
        String::from_utf8_lossy(&bytes).contains("hello-out"),
        "output={bytes:?}"
    );
    assert_eq!(status, ExitStatus::Code(7));
    finish_journal(&mut conn, journal);
}

#[test]
fn env_is_sanitized_and_spawn_env_applies_in_order() {
    let (_root, _daemon, mut conn) = start_standard();
    let journal = jid(21);
    assert!(matches!(conn.open_min(journal), Reply::Opened { .. }));
    let script = concat!(
        "printf 'TERM=%s\\n' \"$TERM\"; ",
        "printf 'LEAK=%s\\n' \"${LATTICE_DAEMON_LEAK-unset}\"; ",
        "printf 'PARENT=%s\\n' \"${LATTICE_PARENT_CHECK-unset}\"; ",
        "printf 'INHERITED=%s\\n' \"$INHERITED_MARKER\"; ",
        "printf 'MARK=%s\\n' \"$MARK\"; ",
        "printf 'IID=%s\\n' \"$LATTICE_INSTANCE_ID\"; ",
        "exit 0"
    );
    let spawned = conn.spawn_shell(
        journal,
        1,
        1,
        &["/bin/sh", "-c", script],
        &[
            "TERM=xterm-256color",
            "MARK=first",
            "MARK=second",
            "LATTICE_INSTANCE_ID=0123456789abcdef0123456789abcdef",
        ],
        "",
        80,
        24,
    );
    assert!(matches!(spawned, Reply::Spawned { .. }));
    send_subscribe(&mut conn, journal, 0);
    let (entries, status) = entries_until_exit(&mut conn);
    let text = String::from_utf8_lossy(&output_bytes(&entries)).into_owned();
    assert!(text.contains("TERM=xterm-256color"), "output={text:?}");
    assert!(text.contains("LEAK=unset"), "output={text:?}");
    assert!(text.contains("PARENT=unset"), "output={text:?}");
    assert!(text.contains("INHERITED=from-daemon"), "output={text:?}");
    assert!(text.contains("MARK=second"), "output={text:?}");
    assert!(
        text.contains("IID=0123456789abcdef0123456789abcdef"),
        "output={text:?}"
    );
    assert_eq!(status, ExitStatus::Code(0));
    finish_journal(&mut conn, journal);
}

#[test]
fn input_and_resize_reach_the_pty() {
    let (_root, _daemon, mut conn) = start_standard();
    let journal = jid(22);
    assert!(matches!(conn.open_min(journal), Reply::Opened { .. }));
    let spawned = conn.spawn_shell(
        journal,
        1,
        1,
        &[
            "/bin/sh",
            "-c",
            "read line; stty size; printf 'got:%s\\n' \"$line\"; exit 0",
        ],
        &["TERM=xterm-256color"],
        "",
        80,
        24,
    );
    assert!(matches!(spawned, Reply::Spawned { .. }));
    send_subscribe(&mut conn, journal, 0);
    conn.send(&Request::Resize {
        journal,
        proc: ProcId::try_new(1).expect("proc"),
        epoch: Epoch::try_new(1).expect("epoch"),
        size: Size::try_new(100, 30).expect("size"),
    });
    let entries = input_ack_and_output(&mut conn, journal, 1, 1, b"hi\n".to_vec(), b"got:");
    let (rest, status) = entries_until_exit(&mut conn);
    let mut all = entries;
    all.extend(rest);
    let text = String::from_utf8_lossy(&output_bytes(&all)).into_owned();
    assert!(text.contains("30 100"), "output={text:?}");
    assert!(text.contains("got:hi"), "output={text:?}");
    assert_eq!(status, ExitStatus::Code(0));
    let resize_entries = all
        .iter()
        .filter(|reply| {
            matches!(
                reply,
                Reply::Entry {
                    kind: lattice_proc_ipc::EntryKind::Resize { .. },
                    ..
                }
            )
        })
        .count();
    assert_eq!(resize_entries, 1, "one resize record per resize");
    finish_journal(&mut conn, journal);
}

#[test]
fn signal_delivers_and_exit_status_reports_signal() {
    let (_root, _daemon, mut conn) = start_standard();
    let journal = jid(23);
    assert!(matches!(conn.open_min(journal), Reply::Opened { .. }));
    let spawned = conn.spawn_shell(
        journal,
        1,
        1,
        &["/bin/sh", "-c", "exec sleep 30"],
        &[],
        "",
        80,
        24,
    );
    assert!(matches!(spawned, Reply::Spawned { .. }));
    send_subscribe(&mut conn, journal, 0);
    conn.send(&Request::Signal {
        journal,
        proc: ProcId::try_new(1).expect("proc"),
        epoch: Epoch::try_new(1).expect("epoch"),
        signo: 15,
    });
    let (_entries, status) = entries_until_exit(&mut conn);
    assert_eq!(status, ExitStatus::Signal(15));
    finish_journal(&mut conn, journal);
}

#[test]
fn close_wait_drop_lifecycle_and_closing_rejects_spawn() {
    let (_root, _daemon, mut conn) = start_standard();
    let journal = jid(24);
    assert!(matches!(conn.open_min(journal), Reply::Opened { .. }));
    let spawned = conn.spawn_shell(
        journal,
        1,
        1,
        &["/bin/sh", "-c", "exec sleep 30"],
        &[],
        "",
        80,
        24,
    );
    assert!(matches!(spawned, Reply::Spawned { .. }));
    assert!(matches!(
        conn.call(&Request::Drop { journal }),
        Reply::Error {
            code: ErrorCode::Busy,
            ..
        }
    ));
    assert_eq!(
        conn.call(&Request::Close {
            journal,
            mode: CloseMode::Close
        }),
        Reply::Closed { journal }
    );
    assert_eq!(
        conn.call(&Request::Close {
            journal,
            mode: CloseMode::Close
        }),
        Reply::Closed { journal }
    );
    let spec = spawn_spec(journal, 2, 2, &["/bin/sh", "-c", "true"], &[], "", 80, 24);
    assert!(matches!(
        conn.call(&Request::Spawn(spec)),
        Reply::Error {
            code: ErrorCode::Closing,
            ..
        }
    ));
    assert_eq!(
        conn.call(&Request::Wait { journal }),
        Reply::Waited { journal }
    );
    assert_eq!(
        conn.call(&Request::Drop { journal }),
        Reply::Dropped { journal }
    );
    assert!(matches!(
        conn.call(&Request::Close {
            journal,
            mode: CloseMode::Close
        }),
        Reply::Error {
            code: ErrorCode::NoSuchJournal,
            ..
        }
    ));
}

#[test]
fn initial_subscribe_receives_live_entries_from_offset_zero() {
    let (_root, _daemon, mut conn) = start_standard();
    let journal = jid(25);
    assert!(matches!(conn.open_min(journal), Reply::Opened { .. }));
    send_subscribe(&mut conn, journal, 0);
    let spawned = conn.spawn_shell(
        journal,
        1,
        1,
        &["/bin/sh", "-c", "printf 'live'; exit 0"],
        &[],
        "",
        80,
        24,
    );
    assert!(matches!(spawned, Reply::Spawned { .. }));
    let entries = entries_until_output(&mut conn, b"live");
    assert!(entries.iter().any(|reply| matches!(
        reply,
        Reply::Entry {
            offset,
            kind: lattice_proc_ipc::EntryKind::Output { .. },
            ..
        } if offset.raw() == 0
    )));
    let (_rest, status) = entries_until_exit(&mut conn);
    assert_eq!(status, ExitStatus::Code(0));
    finish_journal(&mut conn, journal);
}
