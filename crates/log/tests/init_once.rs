//! `init` installs a process-wide subscriber, so this binary holds exactly one test.

use lattice_log::{InitError, Stderr, init};
use std::fs;

#[test]
fn init_writes_json_lines_and_a_second_call_fails() {
    let dir = tempfile::tempdir().unwrap();
    let logs = dir.path().join(lattice_log::LOG_DIR_NAME);
    let guard = init(&logs, "latticed", Stderr::Human).unwrap();
    tracing::info!(target: "lattice_test", "worker started");

    let again = init(&logs, "latticed", Stderr::Off);
    assert!(matches!(again, Err(InitError::AlreadyInitialized)));
    assert_eq!(again.err().unwrap().code(), "log.already_initialized");

    // The first installation is still the active one.
    tracing::info!(target: "lattice_test", "still logging");
    drop(guard);
    let text = fs::read_to_string(logs.join("latticed.jsonl")).unwrap();
    let messages: Vec<String> = text
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
        .map(|v| v["fields"]["message"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(messages, ["worker started", "still logging"]);
}
