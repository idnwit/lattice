//! CLI, startup paths, socket permissions, and graceful exit behavior of
//! `docs/specs/operations/07-latticed-proc.md` (LP-7 to LP-14).
#![cfg(target_os = "linux")]
#![expect(
    clippy::expect_used,
    reason = "CLI integration test fails loudly with bounded waits"
)]

mod common;

use common::{command, os_args, run_binary, start_standard, start_with, wait_child};
use lattice_proc_ipc::{Reply, Request};
use std::io::Read as _;
use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _, symlink};
use std::os::unix::net::UnixListener;
use std::process::ExitStatus;

/// Runs a command expected to exit before [`TIMEOUT`], collecting its output.
fn run_bounded(
    args: &[std::ffi::OsString],
    envs: &[(&str, &str)],
    removes: &[&str],
) -> (ExitStatus, Vec<u8>, Vec<u8>) {
    let mut child = command(args, envs, removes).spawn().expect("spawn");
    let status = wait_child(&mut child);
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    if let Some(mut pipe) = child.stdout.take() {
        pipe.read_to_end(&mut stdout).expect("read stdout");
    }
    if let Some(mut pipe) = child.stderr.take() {
        pipe.read_to_end(&mut stderr).expect("read stderr");
    }
    (status, stdout, stderr)
}

fn stderr_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn version_and_help_print_and_exit_zero() {
    let output = run_binary(&os_args(&["--version"]), &[], &[]);
    assert!(output.status.success(), "case=zero");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("latticed-proc {}\n", env!("CARGO_PKG_VERSION")),
        "case=IU-13 line"
    );
    assert!(output.stderr.is_empty(), "case=stderr_empty");

    let help = run_binary(&os_args(&["--help"]), &[], &[]);
    assert!(help.status.success(), "case=help_zero");
    assert!(
        String::from_utf8_lossy(&help.stdout).contains("serve"),
        "case=help_stdout"
    );
    assert!(help.stderr.is_empty(), "case=help_stderr_empty");
}

#[test]
fn argument_errors_are_proc_usage() {
    let cases: &[(&str, &[&str])] = &[
        ("no_command", &[]),
        ("upgrade", &["upgrade"]),
        ("resume", &["--resume"]),
        ("relative_socket", &["serve", "--socket", "proc.sock"]),
    ];
    for (name, args) in cases {
        let output = run_binary(&os_args(args), &[], &[]);
        assert!(!output.status.success(), "case={name} must fail");
        let stderr = stderr_text(&output.stderr);
        assert!(
            stderr.starts_with("proc.usage: "),
            "case={name} stderr={stderr:?}"
        );
        assert!(output.stdout.is_empty(), "case={name} stdout must be empty");
        assert!(stderr.ends_with('\n'), "case={name} LF");
    }
}

#[test]
fn log_and_runtime_path_failures_are_proc_io() {
    let root = tempfile::tempdir().expect("tempdir");
    let data = root.path().join("data");
    std::fs::create_dir_all(data.join("logs")).expect("logs dir");
    std::fs::set_permissions(data.join("logs"), std::fs::Permissions::from_mode(0o700))
        .expect("logs perms");
    let target = root.path().join("target.jsonl");
    std::fs::write(&target, b"").expect("target");
    symlink(&target, data.join("logs/latticed-proc.jsonl")).expect("log symlink");
    let socket = root.path().join("proc.sock");
    let args = os_args(&[
        "--data-dir",
        data.to_str().expect("utf8"),
        "serve",
        "--socket",
        socket.to_str().expect("utf8"),
    ]);
    let (status, stdout, stderr) = run_bounded(&args, &[], &["XDG_RUNTIME_DIR"]);
    assert!(!status.success(), "log symlink must fail");
    assert!(
        stderr_text(&stderr).starts_with("proc.io: "),
        "stderr={stderr:?}"
    );
    assert!(stdout.is_empty());

    // Symlinked runtime dir.
    let root = tempfile::tempdir().expect("tempdir");
    let data = root.path().join("data");
    let xdg = root.path().join("run");
    std::fs::create_dir_all(&xdg).expect("xdg");
    std::fs::set_permissions(&xdg, std::fs::Permissions::from_mode(0o700)).expect("xdg perms");
    let elsewhere = root.path().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).expect("elsewhere");
    symlink(&elsewhere, xdg.join("lattice")).expect("runtime symlink");
    let args = os_args(&["--data-dir", data.to_str().expect("utf8"), "serve"]);
    let xdg_str = xdg.to_str().expect("utf8");
    let (status, _stdout, stderr) = run_bounded(&args, &[("XDG_RUNTIME_DIR", xdg_str)], &[]);
    assert!(!status.success(), "runtime symlink must fail");
    assert!(
        stderr_text(&stderr).starts_with("proc.io: "),
        "stderr={stderr:?}"
    );

    // Symlinked socket.
    let root = tempfile::tempdir().expect("tempdir");
    let data = root.path().join("data");
    let socket = root.path().join("proc.sock");
    let target = root.path().join("target.sock");
    std::fs::write(&target, b"").expect("target");
    symlink(&target, &socket).expect("socket symlink");
    let args = os_args(&[
        "--data-dir",
        data.to_str().expect("utf8"),
        "serve",
        "--socket",
        socket.to_str().expect("utf8"),
    ]);
    let (status, _stdout, stderr) = run_bounded(&args, &[], &["XDG_RUNTIME_DIR"]);
    assert!(!status.success(), "socket symlink must fail");
    assert!(
        stderr_text(&stderr).starts_with("proc.io: "),
        "stderr={stderr:?}"
    );
}

#[test]
fn socket_refuses_live_daemon_and_replaces_stale_socket() {
    let (root, mut daemon, mut conn) = start_standard();
    let data = root.path().join("data");
    let socket = root.path().join("proc.sock");
    let args = os_args(&[
        "--data-dir",
        data.to_str().expect("utf8"),
        "serve",
        "--socket",
        socket.to_str().expect("utf8"),
    ]);
    let (status, stdout, stderr) = run_bounded(&args, &[], &["XDG_RUNTIME_DIR"]);
    assert!(!status.success(), "second daemon must fail");
    assert!(
        stderr_text(&stderr).starts_with("proc.socket: "),
        "stderr={stderr:?}"
    );
    assert!(stdout.is_empty());
    assert_eq!(conn.call(&Request::List), Reply::Journals(Vec::new()));

    // A stale socket file is replaced.
    daemon.signal(15);
    assert!(daemon.wait_exit().success(), "first daemon stops");
    let root = tempfile::tempdir().expect("tempdir");
    let data = root.path().join("data");
    let socket = root.path().join("proc.sock");
    drop(UnixListener::bind(&socket).expect("stale socket"));
    let args = os_args(&[
        "--data-dir",
        data.to_str().expect("utf8"),
        "serve",
        "--socket",
        socket.to_str().expect("utf8"),
    ]);
    let (_daemon, mut fresh) = start_with(&args, &[], &["XDG_RUNTIME_DIR"], &socket);
    assert_eq!(fresh.call(&Request::List), Reply::Journals(Vec::new()));
}

#[test]
fn default_runtime_dir_permissions_and_socket_mode() {
    let root = tempfile::tempdir().expect("tempdir");
    let data = root.path().join("data");
    let xdg = root.path().join("xdg");
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&xdg)
        .expect("xdg dir");
    let args = os_args(&["--data-dir", data.to_str().expect("utf8"), "serve"]);
    let xdg_str = xdg.to_str().expect("utf8");
    let runtime = xdg.join("lattice");
    let socket = runtime.join("proc.sock");
    let (mut daemon, mut conn) = start_with(&args, &[("XDG_RUNTIME_DIR", xdg_str)], &[], &socket);
    let dir_mode = std::fs::metadata(&runtime)
        .expect("runtime metadata")
        .permissions()
        .mode();
    assert_eq!(dir_mode & 0o777, 0o700, "runtime dir mode");
    let sock_mode = std::fs::metadata(&socket)
        .expect("socket metadata")
        .permissions()
        .mode();
    assert_eq!(sock_mode & 0o777, 0o600, "socket mode");
    assert_eq!(conn.call(&Request::List), Reply::Journals(Vec::new()));
    daemon.signal(15);
    assert!(daemon.wait_exit().success());

    // Relative XDG_RUNTIME_DIR falls back to <data_dir>/run.
    let root = tempfile::tempdir().expect("tempdir");
    let data = root.path().join("data");
    let args = os_args(&["--data-dir", data.to_str().expect("utf8"), "serve"]);
    let fallback = data.join("run/proc.sock");
    let (mut daemon, mut conn) =
        start_with(&args, &[("XDG_RUNTIME_DIR", "relative")], &[], &fallback);
    let mode = std::fs::metadata(data.join("run"))
        .expect("run dir")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700, "fallback runtime dir mode");
    assert_eq!(conn.call(&Request::List), Reply::Journals(Vec::new()));
    daemon.signal(15);
    assert!(daemon.wait_exit().success());
}

#[test]
fn graceful_stop_signals_flush_log_and_exit_zero() {
    for (name, signo) in [("sigterm", 15), ("sigint", 2)] {
        let (root, mut daemon, _conn) = start_standard();
        daemon.signal(signo);
        let status = daemon.wait_exit();
        assert!(status.success(), "case={name} status={status:?}");
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        if let Some(mut pipe) = daemon.child.stdout.take() {
            pipe.read_to_end(&mut stdout).expect("read stdout");
        }
        if let Some(mut pipe) = daemon.child.stderr.take() {
            pipe.read_to_end(&mut stderr).expect("read stderr");
        }
        assert!(stdout.is_empty(), "case={name} stdout={stdout:?}");
        assert!(stderr.is_empty(), "case={name} stderr={stderr:?}");
        let log = std::fs::read_to_string(root.path().join("data/logs/latticed-proc.jsonl"))
            .expect("log file");
        assert!(
            log.lines()
                .any(|line| line.contains("latticed-proc started")),
            "case={name} start line missing: {log}"
        );
        assert!(
            log.lines()
                .any(|line| line.contains("latticed-proc stopped")),
            "case={name} stop line missing: {log}"
        );
        drop(daemon);
    }
}

#[test]
fn startup_creates_owner_only_log_files() {
    let (root, mut daemon, _conn) = start_standard();
    let dir = root.path().join("data/logs");
    let file = dir.join("latticed-proc.jsonl");
    let dir_mode = std::fs::metadata(&dir)
        .expect("log dir")
        .permissions()
        .mode();
    let file_mode = std::fs::metadata(&file)
        .expect("log file")
        .permissions()
        .mode();
    assert_eq!(dir_mode & 0o077, 0, "log dir owner-only");
    assert_eq!(file_mode & 0o077, 0, "log file owner-only");
    daemon.signal(15);
    assert!(daemon.wait_exit().success());
}
