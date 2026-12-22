//! Real PTY child tests for the safe sys wrappers. Linux only because the
//! session scan reads `/proc`.
#![cfg(target_os = "linux")]
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines,
    reason = "real PTY integration test fails loudly with bounded timeouts"
)]

use lattice_proc_sys::{
    ChildStatus, PollFd, PollFlags, PtyRead, PtyWrite, SpawnRequest, poll, processes_in_sessions,
    read_master, reap_any_nonblocking, resize, signal_process, signal_process_group, spawn,
    write_master,
};
use std::io::Write as _;
use std::thread;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(10);

fn request(argv: &[&str], env: &[&str], cwd: Option<&str>, cols: u16, rows: u16) -> SpawnRequest {
    SpawnRequest::new(
        argv.iter().map(|arg| (*arg).to_owned()).collect(),
        env.iter().map(|entry| (*entry).to_owned()).collect(),
        cwd.map(str::to_owned),
        cols,
        rows,
    )
}

fn wait_for_reap(pid: u32) -> ChildStatus {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        while let Some((got, status)) = reap_any_nonblocking().expect("waitpid works") {
            if got == pid {
                return status;
            }
        }
        assert!(Instant::now() < deadline, "child {pid} was not reaped");
        thread::sleep(Duration::from_millis(5));
    }
}

fn read_until(master: &std::os::fd::OwnedFd, needle: &[u8], deadline: Instant) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = [0_u8; 4096];
    while !out.windows(needle.len()).any(|window| window == needle) {
        assert!(Instant::now() < deadline, "missing {needle:?}; got {out:?}");
        let mut fds = [PollFd::new(master, PollFlags::IN)];
        match poll(&mut fds, Some(Duration::from_millis(50))) {
            Ok(_) => {}
            Err(error) => panic!("poll failed: {error}"),
        }
        match read_master(master, &mut buf) {
            Ok(PtyRead::Data(n)) => out.extend_from_slice(&buf[..n]),
            Ok(PtyRead::Eof) => break,
            Ok(PtyRead::WouldBlock) => {}
            Err(error) => panic!("read failed: {error}"),
        }
    }
    out
}

fn drain_after_exit(master: &std::os::fd::OwnedFd, deadline: Instant) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = [0_u8; 4096];
    loop {
        assert!(Instant::now() < deadline, "drain timed out; got {out:?}");
        let mut fds = [PollFd::new(master, PollFlags::IN)];
        match poll(&mut fds, Some(Duration::from_millis(50))) {
            Ok(_) => {}
            Err(error) => panic!("poll failed: {error}"),
        }
        match read_master(master, &mut buf) {
            Ok(PtyRead::Data(n)) => out.extend_from_slice(&buf[..n]),
            Ok(PtyRead::Eof) => return out,
            Ok(PtyRead::WouldBlock) => {}
            Err(error) => panic!("read failed: {error}"),
        }
    }
}

#[test]
fn pty_spawn_io_resize_env_reap_and_signals() {
    // Initial size, new session/controlling tty, env order, and exit code.
    let first = spawn(&request(
        &["/bin/sh", "-c", "stty size; printf ready; exit 3"],
        &["A=1", "A=2", "B=x"],
        Some("/"),
        80,
        24,
    ))
    .expect("spawn first child");
    let pid = first.pid();
    let output = read_until(first.master(), b"ready", Instant::now() + TIMEOUT);
    let text = String::from_utf8_lossy(&output);
    assert!(text.contains("24 80"), "stty size output={text:?}");
    assert_eq!(wait_for_reap(pid), ChildStatus::Exited(3));
    // The process is a session leader: its own pid is its session id.
    assert!(
        processes_in_sessions(&[pid])
            .expect("scan /proc")
            .is_empty()
    );
    drop(first);

    // Env is applied in order, duplicates later win, cwd is applied.
    let dir = tempfile::tempdir().expect("tempdir");
    let cwd = dir.path().to_str().expect("utf8 path");
    let second = spawn(&request(
        &[
            "/bin/sh",
            "-c",
            "pwd; printf 'A=%s B=%s\\n' \"$A\" \"$B\"; env",
        ],
        &["A=1", "A=2", "B=x"],
        Some(cwd),
        80,
        24,
    ))
    .expect("spawn env child");
    let second_pid = second.pid();
    assert_eq!(wait_for_reap(second_pid), ChildStatus::Exited(0));
    let output = drain_after_exit(second.master(), Instant::now() + TIMEOUT);
    let text = String::from_utf8_lossy(&output);
    assert!(text.contains(cwd), "cwd output={text:?}");
    assert!(text.contains("A=2 B=x"), "env output={text:?}");
    assert!(!text.lines().any(|line| line.trim_end() == "A=1"));
    drop(second);

    // Interactive input, resize winsize, session scan, and process signal.
    let third = spawn(&request(
        &[
            "/bin/sh",
            "-c",
            "stty size; read line; stty size; exec sleep 30",
        ],
        &[],
        None,
        80,
        24,
    ))
    .expect("spawn interactive child");
    let third_pid = third.pid();
    let output = read_until(third.master(), b"24 80", Instant::now() + TIMEOUT);
    assert!(String::from_utf8_lossy(&output).contains("24 80"));
    resize(third.master(), 100, 30).expect("resize pty");
    match write_master(third.master(), b"go\n").expect("write input") {
        PtyWrite::Wrote(n) => assert!(n > 0),
        other => panic!("unexpected write outcome {other:?}"),
    }
    let output = read_until(third.master(), b"30 100", Instant::now() + TIMEOUT);
    assert!(String::from_utf8_lossy(&output).contains("30 100"));
    let members = processes_in_sessions(&[third_pid]).expect("scan /proc");
    assert!(
        members
            .iter()
            .any(|member| { member.pid() == third_pid && member.session() == third_pid }),
        "members={members:?}"
    );
    assert!(signal_process(0, 15).is_err());
    assert!(signal_process(third_pid, 0).is_err());
    signal_process(third_pid, 15).expect("signal term");
    assert_eq!(wait_for_reap(third_pid), ChildStatus::Signaled(15));
    drop(third);

    // A quiet child proves nonblocking reads report WouldBlock, and process
    // group signaling reaps it with the signal status.
    let quiet =
        spawn(&request(&["/bin/sleep", "30"], &[], None, 80, 24)).expect("spawn quiet child");
    let quiet_pid = quiet.pid();
    let mut buf = [0_u8; 64];
    match read_master(quiet.master(), &mut buf).expect("nonblocking read") {
        PtyRead::WouldBlock => {}
        other => panic!("expected WouldBlock, got {other:?}"),
    }
    signal_process_group(quiet_pid, 9).expect("signal group");
    assert_eq!(wait_for_reap(quiet_pid), ChildStatus::Signaled(9));
    assert!(signal_process_group(0, 9).is_err());
}

/// Runs only through `child_starts_with_default_signals`, which starts it
/// with the stop signals ignored.
#[test]
#[ignore = "helper process of child_starts_with_default_signals"]
fn ignored_signals_helper() {
    let request = request(
        &["/bin/sh", "-c", "grep SigIgn /proc/self/status; echo done"],
        &[],
        None,
        80,
        24,
    );
    let child = spawn(&request).expect("child spawns");
    let out = read_until(child.master(), b"done", Instant::now() + TIMEOUT);
    std::io::stdout().write_all(&out).expect("stdout works");
}

/// LP-30: a daemon started in the background by a script ignores `SIGINT`;
/// its programs must still stop on Ctrl+C.
#[test]
fn child_starts_with_default_signals() {
    let helper = std::env::current_exe().expect("test binary path");
    let output = std::process::Command::new("/bin/sh")
        .args(["-c", "trap '' INT QUIT HUP TERM; exec \"$0\" \"$@\""])
        .arg(helper)
        .args([
            "ignored_signals_helper",
            "--exact",
            "--ignored",
            "--nocapture",
        ])
        .output()
        .expect("helper runs");
    let text = String::from_utf8_lossy(&output.stdout);
    let mask = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("SigIgn:"))
        .unwrap_or_else(|| panic!("no SigIgn line in {text}"));
    assert_eq!(mask.trim(), "0000000000000000", "{text}");
}
