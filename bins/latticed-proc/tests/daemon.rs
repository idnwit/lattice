//! End to end: the real daemon binary on a temp socket, driven over `lattice-proc-ipc`.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test harness helpers: a failure should abort the test"
)]

mod common;

use std::io::Read;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use common::{Conn, jid, open_and_spawn, start};
use lattice_proc_ipc::{ErrorCode, ExitStatus, FrameDecoder, Offset, OpenSpec, Reply, Request};

#[test]
fn shell_output_then_exit_code_then_drop() {
    let (_daemon, mut conn) = start("sh");
    let j = jid(1);
    open_and_spawn(&mut conn, &j, &["/bin/sh", "-c", "echo hello; exit 3"]);
    conn.send(&Request::Subscribe {
        journal: j.clone(),
        from_off: Offset::from_raw(0),
    });
    let (out, status) = conn.until_exit();
    assert!(
        String::from_utf8_lossy(&out).contains("hello"),
        "out={out:?}"
    );
    assert_eq!(status, ExitStatus::Code(3));

    let Reply::Journals(list) = conn.call(&Request::List) else {
        panic!("list")
    };
    let info = list.iter().find(|i| *i.journal() == j).unwrap();
    assert_eq!(info.meta(), b"meta");
    assert_eq!(
        info.procs().first().unwrap().exit(),
        Some(ExitStatus::Code(3))
    );

    assert_eq!(
        conn.call(&Request::Drop { journal: j.clone() }),
        Reply::Dropped { journal: j }
    );
}

#[test]
fn a_child_gets_no_daemon_var_but_keeps_its_spawn_vars() {
    // 04-worker.md, Child env rules 1-2. The daemon runs with `LATTICE_PROC_SOCK` set.
    let (_daemon, mut conn) = start("env");
    let j = jid(1);
    open_and_spawn(&mut conn, &j, &["/bin/sh", "-c", "env; echo env-done"]);
    conn.send(&Request::Subscribe {
        journal: j,
        from_off: Offset::from_raw(0),
    });
    let (out, _) = conn.until_exit();
    let out = String::from_utf8_lossy(&out);
    assert!(out.contains("env-done"), "out={out}");
    let lattice: Vec<&str> = out
        .lines()
        .filter(|l| l.starts_with("LATTICE_"))
        .map(str::trim_end)
        .collect();
    assert_eq!(lattice, ["LATTICE_TEST=1"], "out={out}");
}

#[test]
fn cat_echoes_input_and_drop_is_busy_while_it_lives() {
    let (_daemon, mut conn) = start("cat");
    let j = jid(2);
    let id = open_and_spawn(&mut conn, &j, &["/bin/cat"]);
    conn.send(&Request::Subscribe {
        journal: j.clone(),
        from_off: Offset::from_raw(0),
    });
    conn.send(&Request::Input {
        id,
        bytes: b"abc\n".to_vec(),
    });
    conn.until_output(b"abc");

    let busy = conn.call(&Request::Drop { journal: j.clone() });
    assert!(
        matches!(
            busy,
            Reply::Error {
                code: ErrorCode::Busy,
                ..
            }
        ),
        "{busy:?}"
    );

    conn.send(&Request::Signal { id, signo: 9 });
    let (_, status) = conn.until_exit();
    assert_eq!(status, ExitStatus::Signal(9));
    assert_eq!(
        conn.call(&Request::Drop { journal: j.clone() }),
        Reply::Dropped { journal: j }
    );
}

#[test]
fn unknown_type_is_unsupported_and_the_connection_stays() {
    let (_daemon, mut conn) = start("unknown");
    conn.send_raw(&[0, 0, 0, 0, 0x7F, 0x00, 0, 0]);
    let reply = conn.recv();
    assert!(
        matches!(
            reply,
            Reply::Error {
                code: ErrorCode::Unsupported,
                ..
            }
        ),
        "{reply:?}"
    );
    assert_eq!(conn.call(&Request::List), Reply::Journals(Vec::new()));
}

#[test]
fn open_twice_is_journal_exists_and_a_tiny_budget_is_malformed() {
    let (_daemon, mut conn) = start("exists");
    // 14-proc-state.md, rule 9: the region, its fixed part included, must fit the budget.
    let tiny = OpenSpec::try_new(jid(3), Vec::new(), 64).unwrap();
    let got = conn.call(&Request::Open(tiny));
    let want = Reply::Error {
        code: ErrorCode::Malformed,
        msg: "proc.budget".into(),
    };
    assert_eq!(got, want);
    let open = OpenSpec::try_new(jid(3), Vec::new(), 16 << 20).unwrap();
    assert!(matches!(
        conn.call(&Request::Open(open.clone())),
        Reply::Opened { .. }
    ));
    let again = conn.call(&Request::Open(open));
    assert!(
        matches!(
            again,
            Reply::Error {
                code: ErrorCode::JournalExists,
                ..
            }
        ),
        "{again:?}"
    );
}

#[test]
fn a_reconnecting_client_finds_the_journal_and_replays_it() {
    let (daemon, mut first) = start("reconnect");
    let j = jid(4);
    let id = open_and_spawn(&mut first, &j, &["/bin/cat"]);
    first.send(&Request::Input {
        id,
        bytes: b"kept\n".to_vec(),
    });
    first.send(&Request::Subscribe {
        journal: j.clone(),
        from_off: Offset::from_raw(0),
    });
    first.until_output(b"kept");
    drop(first);

    let path = daemon.dir.join("proc.sock");
    let sock = UnixStream::connect(path).unwrap();
    sock.set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut second = Conn {
        sock,
        dec: FrameDecoder::new(),
    };
    let Reply::Journals(list) = second.call(&Request::List) else {
        panic!("list")
    };
    let info = list.iter().find(|i| *i.journal() == j).unwrap();
    assert_eq!(info.procs().first().map(|p| p.exit()), Some(None));
    second.send(&Request::Subscribe {
        journal: j,
        from_off: info.range().0,
    });
    second.until_output(b"kept");
}

#[test]
fn malformed_frame_closes_only_that_client() {
    let (daemon, mut bad) = start("malformed");
    // Open (type 2) with an empty payload: required tags missing.
    bad.send_raw(&[0, 0, 0, 0, 0, 2, 0, 0]);
    let reply = bad.recv();
    assert!(
        matches!(
            reply,
            Reply::Error {
                code: ErrorCode::Malformed,
                ..
            }
        ),
        "{reply:?}"
    );
    let mut buf = [0u8; 16];
    assert_eq!(
        bad.sock.read(&mut buf).unwrap(),
        0,
        "connection must be closed"
    );

    let sock = UnixStream::connect(daemon.dir.join("proc.sock")).unwrap();
    let mut good = Conn {
        sock,
        dec: FrameDecoder::new(),
    };
    assert_eq!(good.call(&Request::List), Reply::Journals(Vec::new()));
}
