//! 14-proc-state.md, rule 18: `latticed` ends when its proc connection ends (an upgrade
//! closes every client), so its service restarts it and restart recovery replays.

use super::*;

/// Answers `Hello` and `List`, then hangs up.
async fn hanging_up_daemon(mut sock: UnixStream) {
    let mut dec = lattice_proc_ipc::FrameDecoder::new();
    let mut buf = vec![0u8; 4096];
    loop {
        let Some(frame) = dec.next_frame().unwrap() else {
            let n = sock.read(&mut buf).await.unwrap();
            dec.push(&buf[..n]);
            continue;
        };
        let (reply, last) = match decode_request(&frame).unwrap().unwrap() {
            Request::Hello { version, .. } => {
                let proc_version = None;
                let hello = Reply::Hello {
                    version,
                    features: 0,
                    proc_version,
                };
                (hello, false)
            }
            Request::List => (Reply::Journals(Vec::new()), true),
            _ => continue,
        };
        let mut wire = Vec::new();
        encode_reply(&reply, &mut wire);
        sock.write_all(&wire).await.unwrap();
        if last {
            return;
        }
    }
}

#[tokio::test]
async fn the_host_ends_with_worker_proc_when_the_proc_connection_ends() {
    let (ours, theirs) = UnixStream::pair().unwrap();
    tokio::spawn(hanging_up_daemon(theirs));
    let proc = ProcClient::handshake(ours).await.unwrap();
    let apps = AppsRunner::new(crate::BootEpoch::from_unix_millis(0));
    let (worker_end, _deck_end) = tokio::io::duplex(1024);
    let policy = PeerPolicy::allow_list(vec![id(2)]);
    let host = WorkerHost::new(OneDeck::new(worker_end), proc, policy, apps, echo_loader());
    let ended = tokio::time::timeout(Duration::from_secs(5), host.run())
        .await
        .expect("the host ends within 5 s");
    assert_eq!(ended.unwrap_err().code(), "worker.proc");
}
