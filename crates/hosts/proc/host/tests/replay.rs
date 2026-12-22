//! Process host transaction tests against a Hello-only fake daemon socket:
//! replay mapping, template mismatch, unmapped records, reservations,
//! abort rollback, and discard mode (WH-56, WH-57, WH-65, PR-64, PR-65).
#![expect(
    clippy::expect_used,
    reason = "deterministic test harness failures are test failures"
)]

use std::io::Read as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread;
use std::time::Duration;

use lattice_proc_host::{
    DaemonProcessHost, ProcHostConfig, ProcessSnapshot, ReplayTable, SpawnTemplate,
};
use lattice_proc_ipc::{Offset, Reply, Request, Seq, decode_request, encode_reply};
use lattice_proc_wire::FrameDecoder;
use lattice_wasm_engine::{ProcessHost, ProcessTransactionMode};
use lattice_wasm_runtime::{ProcRef, ProcessError, Signal, Size};

const IID: &str = "00000000000000000000000000000021";
/// Process effects the fake daemon holds for the test to read.
const EFFECT_QUEUE_LEN: usize = 16;

/// Binds a fake daemon that answers `Hello`, reports each process effect to
/// `effects`, and then waits for EOF.
fn hello_server(dir: &Path, effects: SyncSender<Request>) -> PathBuf {
    let path = dir.join("proc.sock");
    let listener = UnixListener::bind(&path).expect("bind");
    thread::spawn(move || {
        while let Ok((stream, _)) = listener.accept() {
            let effects = effects.clone();
            thread::spawn(move || serve_hello(stream, &effects));
        }
    });
    path
}

fn serve_hello(mut stream: UnixStream, effects: &SyncSender<Request>) {
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("timeout");
    let mut decoder = FrameDecoder::new();
    let mut buf = [0_u8; 4096];
    let mut hello = false;
    loop {
        while let Ok(Some(frame)) = decoder.next_frame() {
            let Ok(Some(request)) = decode_request(&frame) else {
                return;
            };
            if !hello {
                match request {
                    Request::Hello { .. } => {
                        let reply = Reply::Hello {
                            version: 1,
                            features: 0,
                        };
                        let mut wire = Vec::new();
                        encode_reply(&reply, &mut wire).expect("encode");
                        use std::io::Write as _;
                        stream.write_all(&wire).expect("write hello");
                        hello = true;
                    }
                    _ => return,
                }
                continue;
            }
            let reply = match request {
                Request::Open { journal, .. } => Reply::Opened {
                    journal,
                    start_off: Offset::new(0),
                    end_off: Offset::new(0),
                    start_seq: Seq::new(0),
                    next_seq: Seq::new(0),
                },
                Request::List => Reply::Journals(Vec::new()),
                Request::Input { .. } | Request::Resize { .. } | Request::Signal { .. } => {
                    // A test that ignores effects has dropped the receiver.
                    let _unobserved = effects.try_send(request);
                    continue;
                }
                _ => continue,
            };
            let mut wire = Vec::new();
            encode_reply(&reply, &mut wire).expect("encode");
            use std::io::Write as _;
            if stream.write_all(&wire).is_err() {
                return;
            }
        }
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => decoder.push(&buf[..n]),
        }
    }
}

fn template() -> SpawnTemplate {
    SpawnTemplate::try_new("shell".to_owned(), vec!["/bin/sh".to_owned()], Vec::new())
        .expect("template")
}

fn host_with(dir: &Path, recovery: Option<ReplayTable>) -> DaemonProcessHost {
    observed_host(dir, recovery).0
}

/// A host whose daemon-bound process effects arrive on the receiver.
fn observed_host(
    dir: &Path,
    recovery: Option<ReplayTable>,
) -> (DaemonProcessHost, Receiver<Request>) {
    let (effects, received) = sync_channel(EFFECT_QUEUE_LEN);
    let socket = hello_server(dir, effects);
    let config = ProcHostConfig::try_new(
        socket,
        IID.to_owned(),
        vec![template()],
        dir.to_string_lossy().into_owned(),
        "/bin/sh".to_owned(),
        recovery,
    )
    .expect("config");
    let host = DaemonProcessHost::new(config).expect("host connects");
    (host, received)
}

fn record(proc: u64, epoch: u64, template: &str) -> ProcessSnapshot {
    ProcessSnapshot::try_new(
        proc,
        epoch,
        template.to_owned(),
        100 + proc as u32,
        80,
        24,
        None,
    )
    .expect("record")
}

fn size() -> Size {
    Size::try_new(80, 24).expect("size")
}

#[test]
fn replay_maps_spawns_and_defers_finish_without_daemon_effects() {
    let dir = tempfile::tempdir().expect("dir");
    let table = ReplayTable::new(vec![record(1, 1, "shell")], 0, 10, 0, 1, false).expect("table");
    let mut host = host_with(dir.path(), Some(table));
    host.begin_transaction(ProcessTransactionMode::Replay);
    let proc = host.spawn("shell", size()).expect("mapped spawn");
    assert_eq!(proc, ProcRef::try_new(1, 1).expect("ref"));
    host.write(proc, b"ignored").expect("dropped write");
    host.resize(proc, Size::try_new(90, 30).expect("size"))
        .expect("dropped resize");
    host.signal(proc, Signal::Term).expect("dropped signal");
    host.finish().expect("deferred finish");
    host.commit_transaction().expect("replay commit");
    assert!(host.take_finish_committed(), "case=finish-after-commit");
    assert!(!host.take_finish_committed(), "case=finish-consumed");
}

/// TE-7: the first input the daemon sees is the live one, so the replayed
/// write before it never left the host.
#[test]
fn replayed_writes_never_reach_the_daemon() {
    let dir = tempfile::tempdir().expect("dir");
    let table = ReplayTable::new(vec![record(1, 1, "shell")], 0, 10, 0, 1, false).expect("table");
    let (mut host, effects) = observed_host(dir.path(), Some(table));
    host.begin_transaction(ProcessTransactionMode::Replay);
    let proc = host.spawn("shell", size()).expect("mapped spawn");
    host.write(proc, b"replayed reply").expect("dropped write");
    host.commit_transaction().expect("replay commit");

    host.begin_transaction(ProcessTransactionMode::Live);
    host.write(proc, b"live").expect("live write");
    host.commit_transaction().expect("live commit");

    let first = effects
        .recv_timeout(Duration::from_secs(5))
        .expect("the live write arrives");
    assert!(
        matches!(&first, Request::Input { bytes, .. } if bytes == b"live"),
        "first effect: {first:?}"
    );
}

#[test]
fn replay_template_mismatch_fails_the_transaction() {
    let dir = tempfile::tempdir().expect("dir");
    let table = ReplayTable::new(vec![record(1, 1, "other")], 0, 10, 0, 1, false).expect("table");
    let mut host = host_with(dir.path(), Some(table));
    host.begin_transaction(ProcessTransactionMode::Replay);
    assert_eq!(host.spawn("shell", size()), Err(ProcessError::SpawnFailed));
    assert_eq!(host.commit_transaction(), Err(ProcessError::SpawnFailed));
}

#[test]
fn replay_with_an_unmapped_table_record_fails_the_commit() {
    let dir = tempfile::tempdir().expect("dir");
    let table = ReplayTable::new(
        vec![record(1, 1, "shell"), record(2, 2, "shell")],
        0,
        20,
        0,
        2,
        false,
    )
    .expect("table");
    let mut host = host_with(dir.path(), Some(table));
    host.begin_transaction(ProcessTransactionMode::Replay);
    let proc = host.spawn("shell", size()).expect("first mapped");
    assert_eq!(proc, ProcRef::try_new(1, 1).expect("ref"));
    assert_eq!(host.commit_transaction(), Err(ProcessError::SpawnFailed));
}

#[test]
fn abort_rolls_back_reservations_and_discard_reserves_without_effects() {
    let dir = tempfile::tempdir().expect("dir");
    let mut host = host_with(dir.path(), None);
    host.begin_transaction(ProcessTransactionMode::Live);
    let first = host.spawn("shell", size()).expect("spawn one");
    let second = host.spawn("shell", size()).expect("spawn two");
    assert_eq!(first, ProcRef::try_new(1, 1).expect("first"));
    assert_eq!(second, ProcRef::try_new(2, 2).expect("second"));
    host.abort_transaction();

    host.begin_transaction(ProcessTransactionMode::Live);
    let again = host.spawn("shell", size()).expect("reservation released");
    assert_eq!(again, ProcRef::try_new(1, 1).expect("again"));
    host.abort_transaction();

    host.begin_transaction(ProcessTransactionMode::Discard);
    let reserved = host.spawn("shell", size()).expect("discard spawn");
    assert_eq!(reserved, ProcRef::try_new(1, 1).expect("reserved"));
    host.write(reserved, b"query").expect("discard write");
    host.finish().expect("discard finish");
    host.abort_transaction();
    assert!(!host.take_finish_committed(), "case=discard-no-finish");
}
