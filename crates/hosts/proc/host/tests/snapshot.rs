//! Snapshot race test: a trim between List and Subscribe advances start_off;
//! the reader detects the stale Gap, re-lists, and returns the fresh window
//! with gap=true (PR-55, WH-58, Minor14).
#![expect(
    clippy::expect_used,
    reason = "deterministic test harness failures are test failures"
)]

use std::io::{Read as _, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::thread;
use std::time::Duration;

use lattice_proc_host::ProcService;
use lattice_proc_ipc::{
    EntryKind, Epoch, JournalId, JournalInfo, Offset, ProcId, Reply, Request, Seq, decode_request,
    encode_reply,
};
use lattice_proc_wire::FrameDecoder;

fn journal() -> JournalId {
    JournalId::from_bytes([0x81; 16])
}

fn info(start_off: u64, start_seq: u64, next_seq: u64) -> JournalInfo {
    JournalInfo::try_new(
        journal(),
        Vec::new(),
        Offset::new(start_off),
        Offset::new(10),
        Seq::new(start_seq),
        Seq::new(next_seq),
        Vec::new(),
    )
    .expect("info")
}

fn serve_connection(
    mut stream: UnixStream,
    index: usize,
    stale: &JournalInfo,
    fresh: &JournalInfo,
) {
    let mut decoder = FrameDecoder::new();
    let mut buf = [0_u8; 4096];
    let mut hello = false;
    loop {
        while let Ok(Some(frame)) = decoder.next_frame() {
            let Ok(Some(request)) = decode_request(&frame) else {
                return;
            };
            let is_subscribe = matches!(request, Request::Subscribe { .. });
            let reply = if !hello {
                hello = true;
                Reply::Hello {
                    version: 1,
                    features: 0,
                }
            } else {
                match (index, request) {
                    (0, Request::List) | (2, Request::List) => {
                        let chosen = if index == 0 {
                            stale.clone()
                        } else {
                            fresh.clone()
                        };
                        Reply::Journals(vec![chosen])
                    }
                    (1, Request::Subscribe { .. }) => Reply::Gap {
                        journal: journal(),
                        new_start: Offset::new(5),
                    },
                    (3, Request::Subscribe { .. }) => Reply::Entry {
                        journal: journal(),
                        offset: Offset::new(5),
                        seq: Seq::new(1),
                        proc: ProcId::try_new(1).expect("proc"),
                        epoch: Epoch::try_new(1).expect("epoch"),
                        kind: EntryKind::Output {
                            bytes: b"ok".to_vec(),
                        },
                    },
                    _ => continue,
                }
            };
            let mut wire = Vec::new();
            encode_reply(&reply, &mut wire).expect("encode");
            if stream.write_all(&wire).is_err() {
                return;
            }
            if is_subscribe && matches!(index, 1 | 3) {
                thread::sleep(Duration::from_millis(50));
                return;
            }
        }
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => decoder.push(&buf[..n]),
        }
    }
}

#[test]
fn snapshot_retries_when_trim_moves_the_window_between_list_and_subscribe() {
    let dir = tempfile::tempdir().expect("dir");
    let socket = dir.path().join("proc.sock");
    let listener = UnixListener::bind(&socket).expect("bind");
    let stale = info(0, 0, 2);
    let fresh = info(5, 1, 2);
    let server = thread::spawn(move || {
        for index in 0..4 {
            let (stream, _) = listener.accept().expect("accept");
            let stale = stale.clone();
            let fresh = fresh.clone();
            thread::spawn(move || serve_connection(stream, index, &stale, &fresh));
        }
    });
    let mut service = ProcService::connect(socket, 1).expect("connect");
    let snapshots = service.recovery_snapshots().expect("snapshots");
    let key = lattice_proc_host::iid_from_journal(&journal());
    let snapshot = snapshots.get(&key).expect("snapshot");
    assert_eq!(snapshot.start_off(), 5, "case=fresh-start");
    assert!(snapshot.gap(), "case=gap-recorded");
    assert_eq!(snapshot.entries().len(), 1, "case=retained-entry");
    assert_eq!(snapshot.entries()[0].seq(), 1, "case=seq");
    server.join().expect("server");
}
