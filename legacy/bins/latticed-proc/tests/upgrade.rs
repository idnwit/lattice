//! In-place upgrade end to end (14-proc-state.md › Verification): the real daemon `execve`s
//! itself and keeps its pid, its children, its journals and their PTYs.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test harness helpers: a failure should abort the test"
)]

mod common;

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use common::{connect, jid, open_and_spawn, start};
use lattice_proc_ipc::{ErrorCode, ExitStatus, Offset, Reply, Request, SOCKET_ENV};

const BIN: &str = env!("CARGO_BIN_EXE_latticed-proc");

/// Writes an executable file through a child `sh`, never through an fd of this process.
/// Tests run on parallel threads: a sibling that forks while this process holds a write fd
/// gives its child a copy until that child execs, and running the file meanwhile fails with
/// `ETXTBSY` (Linux). Test harness only: the daemon is single-threaded and writes no binaries.
fn write_exec(path: &Path, contents: &[u8]) {
    let mut sh = Command::new("/bin/sh")
        .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    // Dropping stdin closes the pipe: `cat` sees the end.
    sh.stdin.take().unwrap().write_all(contents).unwrap();
    assert!(sh.wait().unwrap().success(), "write {}", path.display());
}

#[test]
fn an_upgrade_keeps_the_pid_the_journal_and_the_pty() {
    let (mut daemon, mut conn) = start("upgrade");
    let j = jid(5);
    let id = open_and_spawn(&mut conn, &j, &["/bin/cat"]);
    conn.send(&Request::Subscribe {
        journal: j.clone(),
        from_off: Offset::from_raw(0),
    });
    conn.send(&Request::Input {
        id,
        bytes: b"before\n".to_vec(),
    });
    // The tty echo, then cat's own copy: nothing more comes until the next input.
    conn.until_output(b"before\r\nbefore\r\n");
    let Reply::Journals(before) = conn.call(&Request::List) else {
        panic!("list")
    };

    let path = BIN.as_bytes().to_vec();
    assert_eq!(conn.call(&Request::Upgrade { path }), Reply::Upgrading);
    let mut rest = Vec::new();
    conn.sock.read_to_end(&mut rest).unwrap();

    // Rule 15: the same process (the test's child handle) now runs the new image.
    let mut conn = connect(&daemon.dir);
    assert!(
        daemon.child.try_wait().unwrap().is_none(),
        "the daemon pid lives on"
    );
    let Reply::Journals(after) = conn.call(&Request::List) else {
        panic!("list")
    };
    assert_eq!(after, before, "same journal range, same child pid");
    conn.send(&Request::Subscribe {
        journal: j.clone(),
        from_off: after[0].range().0,
    });
    conn.until_output(b"before");
    conn.send(&Request::Input {
        id,
        bytes: b"after\n".to_vec(),
    });
    conn.until_output(b"after");
    conn.send(&Request::Signal { id, signo: 9 });
    assert_eq!(conn.until_exit().1, ExitStatus::Signal(9));
}

#[test]
fn a_binary_that_fails_the_layout_check_is_refused() {
    // Rule 14: `/usr/bin/false --check-layout 1` exits 1; a relative path never runs.
    let (_daemon, mut conn) = start("refused");
    for path in [&b"/usr/bin/false"[..], b"latticed-proc"] {
        let got = conn.call(&Request::Upgrade {
            path: path.to_vec(),
        });
        let ok = matches!(
            got,
            Reply::Error {
                code: ErrorCode::Upgrade,
                ..
            }
        );
        assert!(ok, "case={} got={got:?}", String::from_utf8_lossy(path));
    }
    assert_eq!(conn.call(&Request::List), Reply::Journals(Vec::new()));
}

#[test]
fn the_upgrade_command_skips_an_equal_version_unless_forced() {
    let (daemon, _conn) = start("command");
    let sock = daemon.dir.join("proc.sock");
    let run = |args: &[&str]| {
        let out = Command::new(BIN)
            .args(args)
            .env(SOCKET_ENV, &sock)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        (
            out.status.code(),
            text + &String::from_utf8_lossy(&out.stderr),
        )
    };
    let (code, out) = run(&["upgrade"]);
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("already runs"), "{out}");
    let (code, out) = run(&["upgrade", "--force"]);
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("upgraded in place"), "{out}");
    let version = run(&["--version"]).1;
    assert_eq!(
        version.trim(),
        format!("latticed-proc {}", common::build_version())
    );
    assert_eq!(run(&["--check-layout", "1"]).0, Some(0));
    assert_eq!(run(&["--check-layout", "2"]).0, Some(1));
}

#[test]
fn a_failed_resume_runs_the_previous_binary_once() {
    // Rule 17: a resume that fails its checks `execve`s `latticed-proc.prev` beside it with
    // the same arguments; `.prev` itself never falls back again.
    let dir = std::env::temp_dir().join(format!("lp-{}-prev", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let new = dir.join("latticed-proc");
    let bin = std::fs::read(BIN).unwrap();
    write_exec(&new, &bin);
    let marker = dir.join("marker");
    let script = format!("#!/bin/sh\necho \"$@\" > '{}'\n", marker.display());
    let prev = dir.join("latticed-proc.prev");
    write_exec(&prev, script.as_bytes());
    // fd 97 is not open: the duplicate fails, so the region check fails.
    let status = Command::new(&new)
        .args(["--resume", "97"])
        .env("LATTICE_DATA_DIR", &dir)
        .status()
        .unwrap();
    assert!(status.success(), "the script ran in its place: {status}");
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), "--resume 97\n");

    write_exec(&prev, &bin);
    let out = Command::new(&prev)
        .args(["--resume", "97"])
        .env("LATTICE_DATA_DIR", &dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_failed_execve_keeps_the_old_image_serving() {
    // Rule 15. The script passes the check, then makes itself unexecutable: `execve` fails.
    // A failed `execve` leaves SIGPIPE at its default, so a write to a client that stopped
    // reading must still not kill the daemon.
    let (mut daemon, mut conn) = start("execfail");
    let script = daemon.dir.join("vanishing");
    write_exec(&script, b"#!/bin/sh\nchmod 000 \"$0\"\nexit 0\n");
    let path = script.as_os_str().as_encoded_bytes().to_vec();
    assert_eq!(conn.call(&Request::Upgrade { path }), Reply::Upgrading);
    conn.sock.read_to_end(&mut Vec::new()).unwrap();

    let mut gone = connect(&daemon.dir);
    let j = jid(6);
    open_and_spawn(
        &mut gone,
        &j,
        &["/bin/sh", "-c", "yes | head -c 4000000; sleep 5"],
    );
    gone.send(&Request::Subscribe {
        journal: j,
        from_off: Offset::from_raw(0),
    });
    // The client stops reading but keeps the socket: the daemon's next write gets EPIPE.
    gone.sock.shutdown(std::net::Shutdown::Read).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(500));
    let mut conn = connect(&daemon.dir);
    assert!(matches!(conn.call(&Request::List), Reply::Journals(l) if l.len() == 1));
    assert!(
        daemon.child.try_wait().unwrap().is_none(),
        "the old image still serves"
    );
}
