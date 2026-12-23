//! The data dir lock and control socket of the real `latticed` (PAIR-75).
#![expect(
    clippy::expect_used,
    reason = "test failures are explicit harness failures"
)]

mod common;

use common::{DEADLINE, Daemon, exit_code, fake_proc, free_port, loopback, run, worker_config};
use lattice_node::{ControlClient, NODE_SOCKET};

#[test]
fn a_running_latticed_holds_its_data_dir_and_serves_the_socket() {
    let worker = tempfile::tempdir().expect("worker");
    let port = free_port();
    worker_config(worker.path(), port, &[]);
    let _proc = fake_proc(worker.path());
    let daemon = Daemon::start(worker.path(), port);

    let mut client = ControlClient::connect(worker.path())
        .expect("socket")
        .expect("latticed answers");
    client.send("status", "").expect("send");
    let answer = client.line(DEADLINE).expect("answer");
    assert_eq!(answer, "error node.unsupported", "case=stub");

    let second = loopback(free_port()).to_string();
    let data = worker.path().to_str().expect("utf-8 path");
    let output = run(&["--data-dir", data, "run", "--bind", &second]);
    assert_eq!(exit_code(&output), "node.in_use", "case=PAIR-75");

    let (status, _, stderr) = daemon.stop("TERM");
    assert!(status.success(), "case=stop {stderr}");
    assert!(!worker.path().join(NODE_SOCKET).exists(), "case=removed");
}
