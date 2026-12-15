//! Ordered input writer tests against a multi-connection fake daemon:
//! Write/Resize/Signal sequencing on one process connection (PR-48) and
//! prompt writer exit when the host drops with an unacked Input (PR-45).
#![expect(
    clippy::expect_used,
    reason = "deterministic test harness failures are test failures"
)]

use std::io::{Read as _, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use lattice_proc_host::{DaemonProcessHost, ProcHostConfig, SpawnTemplate};
use lattice_proc_ipc::{Offset, Reply, Request, Seq, TemplateName, decode_request, encode_reply};
use lattice_proc_wire::FrameDecoder;
use lattice_wasm_engine::{ProcessHost, ProcessTransactionMode};
use lattice_wasm_runtime::{Signal, Size};

const IID: &str = "00000000000000000000000000000091";

fn fake_daemon(dir: &Path) -> (PathBuf, Receiver<(usize, &'static str)>) {
    let path = dir.join("proc.sock");
    let listener = UnixListener::bind(&path).expect("bind");
    let (tx, rx) = sync_channel(64);
    thread::spawn(move || {
        let mut next = 0_usize;
        while let Ok((stream, _)) = listener.accept() {
            let conn = next;
            next += 1;
            let tx = tx.clone();
            thread::spawn(move || serve_conn(stream, conn, &tx));
        }
    });
    (path, rx)
}

fn serve_conn(mut stream: UnixStream, conn: usize, tx: &SyncSender<(usize, &'static str)>) {
    stream
        .set_read_timeout(Some(Duration::from_millis(50)))
        .expect("timeout");
    let mut decoder = FrameDecoder::new();
    let mut buf = [0_u8; 8192];
    let mut deadline: Option<Instant> = None;
    loop {
        while let Ok(Some(frame)) = decoder.next_frame() {
            let Ok(Some(request)) = decode_request(&frame) else {
                return;
            };
            handle_request(&mut stream, conn, request, tx, &mut deadline);
        }
        match stream.read(&mut buf) {
            Ok(0) => {
                let _sent = tx.send((conn, "Eof"));
                return;
            }
            Ok(n) => decoder.push(&buf[..n]),
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                if deadline.is_some_and(|at| Instant::now() >= at) {
                    let _sent = tx.send((conn, "Timeout"));
                    return;
                }
            }
            Err(_) => return,
        }
    }
}

fn send(stream: &mut UnixStream, reply: &Reply) {
    let mut wire = Vec::new();
    encode_reply(reply, &mut wire).expect("encode");
    drop(stream.write_all(&wire));
}

fn handle_request(
    stream: &mut UnixStream,
    conn: usize,
    request: Request,
    tx: &SyncSender<(usize, &'static str)>,
    deadline: &mut Option<Instant>,
) {
    match request {
        Request::Hello { .. } => send(
            stream,
            &Reply::Hello {
                version: 1,
                features: 0,
            },
        ),
        Request::Open { journal, .. } => send(
            stream,
            &Reply::Opened {
                journal,
                start_off: Offset::new(0),
                end_off: Offset::new(0),
                start_seq: Seq::new(0),
                next_seq: Seq::new(0),
            },
        ),
        Request::Spawn(spec) => send(
            stream,
            &Reply::Spawned {
                journal: spec.journal(),
                proc: spec.proc(),
                epoch: spec.epoch(),
                pid: 4242,
                template: TemplateName::try_new(spec.template().to_owned()).expect("template"),
            },
        ),
        Request::Input { .. } => {
            let _sent = tx.send((conn, "Input"));
            *deadline = Some(Instant::now() + Duration::from_secs(2));
        }
        Request::Resize { .. } => {
            let _sent = tx.send((conn, "Resize"));
        }
        Request::Signal { .. } => {
            let _sent = tx.send((conn, "Signal"));
        }
        Request::List => {
            let _sent = tx.send((conn, "List"));
            send(stream, &Reply::Journals(Vec::new()));
        }
        _ => {}
    }
}

fn host(dir: &Path, socket: PathBuf) -> DaemonProcessHost {
    let template =
        SpawnTemplate::try_new("shell".to_owned(), vec!["/bin/sh".to_owned()], Vec::new())
            .expect("template");
    let config = ProcHostConfig::try_new(
        socket,
        IID.to_owned(),
        vec![template],
        dir.to_string_lossy().into_owned(),
        "/bin/sh".to_owned(),
        None,
    )
    .expect("config");
    DaemonProcessHost::new(config).expect("host")
}

fn size() -> Size {
    Size::try_new(80, 24).expect("size")
}

#[test]
fn write_resize_signal_keep_order_on_one_process_connection() {
    let dir = tempfile::tempdir().expect("dir");
    let (socket, records) = fake_daemon(dir.path());
    let mut host = host(dir.path(), socket);
    host.begin_transaction(ProcessTransactionMode::Live);
    let proc = host.spawn("shell", size()).expect("spawn");
    host.commit_transaction().expect("spawn commit");
    host.begin_transaction(ProcessTransactionMode::Live);
    host.write(proc, b"ordered").expect("write");
    host.resize(proc, size()).expect("resize");
    host.signal(proc, Signal::Kill).expect("signal");
    host.commit_transaction().expect("ordered commit");

    let mut events = Vec::new();
    while let Ok(event) = records.try_recv() {
        events.push(event);
    }
    let ordered: Vec<_> = events
        .iter()
        .filter(|(_, label)| matches!(*label, "Input" | "Resize" | "Signal"))
        .collect();
    assert_eq!(
        ordered.iter().map(|(_, label)| *label).collect::<Vec<_>>(),
        vec!["Input", "Resize", "Signal"],
        "case=effect-order events={events:?}"
    );
    let conn = ordered[0].0;
    assert!(
        ordered.iter().all(|(got, _)| *got == conn),
        "case=one-connection events={events:?}"
    );
}

#[test]
fn dropping_host_exits_writer_with_unacked_input() {
    let dir = tempfile::tempdir().expect("dir");
    let (socket, records) = fake_daemon(dir.path());
    let mut host = host(dir.path(), socket);
    host.begin_transaction(ProcessTransactionMode::Live);
    let proc = host.spawn("shell", size()).expect("spawn");
    host.commit_transaction().expect("spawn commit");
    host.begin_transaction(ProcessTransactionMode::Live);
    host.write(proc, b"stalled").expect("write");
    host.commit_transaction().expect("write commit");

    let deadline = Instant::now() + Duration::from_secs(3);
    let mut input_conn = None;
    while Instant::now() < deadline && input_conn.is_none() {
        if let Ok((conn, label)) = records.recv_timeout(Duration::from_millis(100))
            && label == "Input"
        {
            input_conn = Some(conn);
        }
    }
    let input_conn = input_conn.expect("writer sent Input");
    drop(host);

    let deadline = Instant::now() + Duration::from_secs(3);
    let mut eof = false;
    while Instant::now() < deadline && !eof {
        match records.recv_timeout(Duration::from_millis(100)) {
            Ok((conn, "Eof")) if conn == input_conn => eof = true,
            Ok((conn, "Timeout")) if conn == input_conn => {
                panic!("writer connection lingered after host drop");
            }
            _ => {}
        }
    }
    assert!(eof, "case=writer-client-closed");
}
