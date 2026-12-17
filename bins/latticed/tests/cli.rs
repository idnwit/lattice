//! The command line, startup order, and exit behavior of
//! `docs/specs/operations/05-latticed.md` (LD-1 to LD-24).
#![expect(
    clippy::expect_used,
    reason = "test failures are explicit harness failures"
)]

mod common;

use common::{
    Daemon, exit_code, fake_proc, free_port, identity, loopback, run, seed_projects, worker_config,
};
use lattice_pairing::{Config, Role, save_config};
use std::net::UdpSocket;

#[test]
fn version_and_help_print_and_exit_zero() {
    let output = run(&["--version"]);
    assert!(output.status.success(), "case=zero");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("latticed {}\n", env!("CARGO_PKG_VERSION")),
        "case=IU-13 line"
    );
    assert!(output.stderr.is_empty(), "case=stderr_empty");

    let help = run(&["--help"]);
    assert!(help.status.success(), "case=help_zero");
    assert!(
        String::from_utf8_lossy(&help.stdout).contains("run"),
        "case=help_stdout"
    );
    assert!(help.stderr.is_empty(), "case=help_stderr_empty");
}

#[test]
fn argument_errors_are_latticed_usage() {
    let dir = tempfile::tempdir().expect("dir");
    let data = dir.path().to_str().expect("utf-8 path");
    let cases: [(&str, &[&str]); 4] = [
        ("no_command", &[]),
        (
            "zero_port",
            &["--data-dir", data, "run", "--bind", "127.0.0.1:0"],
        ),
        (
            "dns_name",
            &["--data-dir", data, "run", "--bind", "localhost:9000"],
        ),
        (
            "relay_flag",
            &[
                "--data-dir",
                data,
                "run",
                "--bind",
                "127.0.0.1:9000",
                "--relay",
                "127.0.0.1:1",
            ],
        ),
    ];
    for (name, args) in cases {
        assert_eq!(exit_code(&run(args)), "latticed.usage", "case={name}");
    }
}

/// Runs `latticed run` on `dir` at a free port to completion.
fn run_on(dir: &std::path::Path) -> std::process::Output {
    let bind = loopback(free_port()).to_string();
    run(&[
        "--data-dir",
        dir.to_str().expect("utf-8 path"),
        "run",
        "--bind",
        &bind,
    ])
}

// LD-3, LD-17, LD-24: config failures keep their PAIR class and write
// nothing to the data dir.
#[test]
fn config_failures_keep_their_pair_class_and_write_nothing() {
    let missing = tempfile::tempdir().expect("dir");
    assert_eq!(
        exit_code(&run_on(missing.path())),
        "config.io",
        "case=missing"
    );
    let corrupt = tempfile::tempdir().expect("dir");
    std::fs::write(corrupt.path().join("config.toml"), "[node\n").expect("write");
    assert_eq!(
        exit_code(&run_on(corrupt.path())),
        "config.parse",
        "case=corrupt"
    );
    let deck = tempfile::tempdir().expect("dir");
    save_config(
        deck.path(),
        &Config::new(Role::Deck, Vec::new(), None).expect("deck"),
    )
    .expect("write");
    assert_eq!(
        exit_code(&run_on(deck.path())),
        "latticed.role",
        "case=role"
    );
    for (name, dir) in [
        ("missing", &missing),
        ("corrupt", &corrupt),
        ("role", &deck),
    ] {
        assert!(!dir.path().join("logs").exists(), "case={name} no logs");
        assert!(
            !dir.path().join("identity.key").exists(),
            "case={name} no identity"
        );
    }
}

// LD-6, PAIR-25: a corrupt identity is never regenerated.
#[test]
fn a_corrupt_identity_is_identity_corrupt() {
    let dir = tempfile::tempdir().expect("dir");
    worker_config(dir.path(), free_port(), &[]);
    let _proc = fake_proc(dir.path());
    let key = dir.path().join(lattice_pairing::IDENTITY_KEY_FILE);
    std::fs::write(&key, b"short").expect("write");
    set_owner_only(&key);
    assert_eq!(
        exit_code(&run_on(dir.path())),
        "identity.corrupt",
        "case=corrupt"
    );
}

#[cfg(unix)]
fn set_owner_only(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).expect("chmod");
}

#[cfg(not(unix))]
fn set_owner_only(_path: &std::path::Path) {}

// LD-20, LG-3, LG-18: an unusable log directory stops the start.
#[test]
fn an_unusable_log_dir_is_latticed_io() {
    let dir = tempfile::tempdir().expect("dir");
    worker_config(dir.path(), free_port(), &[]);
    std::fs::write(dir.path().join("logs"), b"not a directory").expect("write");
    assert_eq!(exit_code(&run_on(dir.path())), "latticed.io", "case=file");
}

// LD-15, PJ-42: a corrupt durable store stops the start.
#[test]
fn a_corrupt_project_store_is_latticed_store() {
    let dir = tempfile::tempdir().expect("dir");
    worker_config(dir.path(), free_port(), &[]);
    std::fs::write(
        dir.path().join(lattice_app_runtime::PRJ_STORE_FILE),
        "[[projects]\n",
    )
    .expect("write");
    assert_eq!(
        exit_code(&run_on(dir.path())),
        "latticed.store",
        "case=project store"
    );
}

// LD-22, PP-54: a package dir the cache does not own stops the start.
#[test]
fn a_foreign_package_dir_is_latticed_store() {
    let dir = tempfile::tempdir().expect("dir");
    worker_config(dir.path(), free_port(), &[]);
    std::fs::create_dir(dir.path().join("packages")).expect("dir");
    std::fs::write(dir.path().join("packages").join("foreign"), b"x").expect("write");
    assert_eq!(
        exit_code(&run_on(dir.path())),
        "latticed.store",
        "case=package dir"
    );
}

#[test]
fn a_taken_port_is_latticed_bind() {
    let dir = tempfile::tempdir().expect("dir");
    let _proc = fake_proc(dir.path());
    let taken = UdpSocket::bind(loopback(0)).expect("hold a port");
    let port = taken.local_addr().expect("addr").port();
    worker_config(dir.path(), port, &[]);
    let bind = loopback(port).to_string();
    let output = run(&[
        "--data-dir",
        dir.path().to_str().expect("utf-8"),
        "run",
        "--bind",
        &bind,
    ]);
    assert_eq!(exit_code(&output), "latticed.bind", "case=bind");
}

// LD-18, LD-19, LG-4: a stop signal exits zero after flushing the log, and
// nothing reaches stdout; a restart appends to the same log.
#[test]
fn a_stop_signal_exits_zero_with_a_flushed_log() {
    let dir = tempfile::tempdir().expect("dir");
    let port = free_port();
    worker_config(dir.path(), port, &[]);
    seed_projects(dir.path(), dir.path());
    identity(dir.path());
    let _proc = fake_proc(dir.path());
    for (round, signal) in ["TERM", "INT"].into_iter().enumerate() {
        let daemon = Daemon::start(dir.path(), port);
        let (status, stdout, stderr) = daemon.stop(signal);
        assert!(status.success(), "case={signal} zero stderr={stderr}");
        assert!(stdout.is_empty(), "case={signal} LD-19 stdout");
        let log =
            std::fs::read_to_string(dir.path().join("logs").join("latticed.jsonl")).expect("log");
        assert_eq!(
            log.matches("latticed stopped").count(),
            round + 1,
            "case={signal} flushed"
        );
        assert!(
            log.lines()
                .all(|line| serde_json::from_str::<serde_json::Value>(line).is_ok()),
            "case=LG-5"
        );
    }
}

// LD-15, WST-6: a corrupt workspace store stops the start.
#[test]
fn a_corrupt_workspace_store_is_latticed_store() {
    let dir = tempfile::tempdir().expect("dir");
    worker_config(dir.path(), free_port(), &[]);
    std::fs::write(
        dir.path().join(lattice_app_runtime::WSPC_STORE_FILE),
        [0xff, 0x00, 0x13, 0x37],
    )
    .expect("write");
    assert_eq!(
        exit_code(&run_on(dir.path())),
        "latticed.store",
        "case=workspace store"
    );
}

// LD-15, IDR-3, WST-6, WST-8: a corrupt or oversized instance store stops
// the start as `latticed.store`.
#[test]
fn a_corrupt_or_oversized_instance_store_is_latticed_store() {
    let oversized = vec![b'#'; lattice_app_runtime::IDIR_STORE_MAX_BYTES + 1];
    let cases: [(&str, Vec<u8>); 2] = [
        ("corrupt", vec![0xff, 0x00, 0x13, 0x37]),
        ("oversized", oversized),
    ];
    for (name, bytes) in cases {
        let dir = tempfile::tempdir().expect("dir");
        worker_config(dir.path(), free_port(), &[]);
        std::fs::write(dir.path().join(lattice_app_runtime::IDIR_STORE_FILE), bytes)
            .expect("write");
        assert_eq!(
            exit_code(&run_on(dir.path())),
            "latticed.store",
            "case={name}"
        );
    }
}

// FSR-3, LD-23: a configured project root that does not resolve to an
// existing directory stops the start.
#[test]
fn an_unresolvable_project_root_is_latticed_roots() {
    let dir = tempfile::tempdir().expect("dir");
    worker_config(dir.path(), free_port(), &[]);
    let missing = dir.path().join("missing").display().to_string();
    let config = std::fs::read_to_string(dir.path().join("config.toml")).expect("config");
    std::fs::write(
        dir.path().join("config.toml"),
        format!("{config}\n[worker]\nproject_roots = [\"{missing}\"]\n"),
    )
    .expect("write");
    assert_eq!(
        exit_code(&run_on(dir.path())),
        "latticed.roots",
        "case=missing root"
    );
}

// LD-28, LP-8: an unreachable process daemon is latticed.proc at startup.
#[test]
fn a_missing_process_daemon_is_latticed_proc() {
    let dir = tempfile::tempdir().expect("dir");
    worker_config(dir.path(), free_port(), &[]);
    seed_projects(dir.path(), dir.path());
    identity(dir.path());
    assert_eq!(
        exit_code(&run_on(dir.path())),
        "latticed.proc",
        "case=missing"
    );
}
