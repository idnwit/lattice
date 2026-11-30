//! `serve_pairings` over an in-memory transport.

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "test fake"
)]

use super::*;
use crate::invite::{InvitePhase, PendingInvite};
use bytes::Bytes;
use lattice_key::{NodeKey, SecretKeyBytes};
use lattice_sync_proto::PAIR_TIMEOUT;
use lattice_transport::{LinkStatus, PathInfo, PathKind};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::sync::mpsc;

fn id(seed: u8) -> NodeId {
    NodeKey::from_secret(SecretKeyBytes::new([seed; 32])).node_id()
}

fn secret() -> PairSecret {
    PairSecret::new([7; 32])
}

fn wrong() -> PairSecret {
    PairSecret::new([8; 32])
}

/// The contact a worker `peer` sends: its own address.
fn worker_contact(peer: NodeId) -> Contact {
    Contact::new(peer, "192.168.1.5:7441".parse().unwrap())
}

/// A `Waiting` invite with [`secret`].
fn waiting() -> PendingInvite {
    let mut p = PendingInvite::new(secret());
    p.registered(Contact::new(id(1), "192.168.1.9:5000".parse().unwrap()));
    p
}

mod fake;
use fake::{Closed, Scripted, Workers};

mod invites;

/// What a scripted worker does.
#[derive(Clone, Copy, PartialEq)]
enum Script {
    /// Sends `PairRequest` and reads the answer.
    Request,
    /// Connects and sends nothing.
    Silent,
    /// Sends `PairRequest` with a contact that names another node.
    OtherContact,
}

async fn worker(
    (mut to_deck, mut from_deck): (DuplexStream, DuplexStream),
    peer: NodeId,
    secret: PairSecret,
    script: Script,
) -> Option<Message> {
    if script == Script::Silent {
        // Holds the pipes open and says nothing.
        std::future::pending::<()>().await;
    }
    let req = Message::PairRequest {
        secret,
        name: "build\n01".to_owned(),
        contact: worker_contact(if script == Script::OtherContact {
            id(99)
        } else {
            peer
        }),
    };
    let mut wire = Vec::new();
    encode(&req, &mut wire).unwrap();
    to_deck.write_all(&wire).await.unwrap();
    let mut dec = FrameDecoder::new();
    let mut buf = vec![0u8; 1024];
    loop {
        if let Some(Decoded::Message(m)) = dec.next().unwrap() {
            return Some(m);
        }
        let n = from_deck.read(&mut buf).await.unwrap();
        if n == 0 {
            return None;
        }
        dec.push(&buf[..n]);
    }
}

/// Starts one scripted worker connection on `tx`: its close slot and its task.
fn dial(
    tx: &mpsc::UnboundedSender<Scripted>,
    peer: NodeId,
    secret: PairSecret,
    script: Script,
) -> (Closed, tokio::task::JoinHandle<Option<Message>>) {
    let (w_to_d, d_from_w) = tokio::io::duplex(4096);
    let (d_to_w, w_from_d) = tokio::io::duplex(4096);
    let task = tokio::spawn(worker((w_to_d, w_from_d), peer, secret, script));
    let closed = Closed::default();
    tx.send((peer, d_from_w, d_to_w, closed.clone())).unwrap();
    (closed, task)
}

fn closed(slot: &Closed) -> Option<CloseReason> {
    *slot.lock().unwrap()
}

/// Saved workers, in order, and the events seen while saving.
type Log = Arc<Mutex<Vec<String>>>;

type Server =
    PairingServer<Box<dyn Fn(&PairedWorker) -> Result<(), String>>, Box<dyn Fn(&PairedWorker)>>;

fn server(log: &Log, fail_save: bool) -> (Server, Invites) {
    let saved = log.clone();
    let heard = log.clone();
    PairingServer::new(
        "minh-mbp".to_owned(),
        Box::new(move |w: &PairedWorker| {
            if fail_save {
                return Err("deck.workers_write".to_owned());
            }
            saved
                .lock()
                .unwrap()
                .push(format!("saved {} {}", w.name, w.contact));
            Ok(())
        }),
        Box::new(move |w: &PairedWorker| heard.lock().unwrap().push(format!("paired {}", w.id()))),
    )
}

/// Runs `body` while the deck serves pairings on a fresh fake transport; the server ends
/// with it.
async fn with_deck<F: Future<Output = ()>>(
    server: Server,
    body: impl FnOnce(mpsc::UnboundedSender<Scripted>) -> F,
) {
    let (tx, rx) = mpsc::unbounded_channel();
    let transport = Workers(tokio::sync::Mutex::new(rx));
    let sleep = || tokio::time::sleep(PAIR_TIMEOUT);
    tokio::select! {
        e = serve_pairings(&transport, server, sleep) => panic!("serving stopped: {e:?}"),
        () = body(tx) => {}
    }
}

/// specs/01-pairing.md, Invariant 2 and rules 8–9.
#[tokio::test]
async fn deck_saves_before_pair_ok() {
    let log = Log::default();
    let (mut srv, invites) = server(&log, false);
    srv.set_invite(waiting());
    with_deck(srv, |tx| async move {
        let (bad, bad_task) = dial(&tx, id(3), wrong(), Script::Request);
        assert_eq!(
            bad_task.await.unwrap(),
            None,
            "a wrong secret gets no answer"
        );
        assert_eq!(closed(&bad), Some(CloseReason::Refused));
        assert!(
            log.lock().unwrap().is_empty(),
            "nothing saved after a bad secret"
        );

        let (good, task) = dial(&tx, id(2), secret(), Script::Request);
        let reply = task.await.unwrap();
        assert_eq!(
            reply,
            Some(Message::PairOk {
                name: "minh-mbp".to_owned()
            })
        );
        let want = format!("saved build 01 {}", worker_contact(id(2)));
        assert_eq!(
            log.lock().unwrap().first(),
            Some(&want),
            "saved before PairOk"
        );
        assert_eq!(
            closed(&good),
            None,
            "a successful connection is never closed"
        );
        let phase = phase(&invites).await;
        assert_eq!(phase, Some(InvitePhase::Paired("build 01".to_owned())));
    })
    .await;
}

/// The current invite's phase, read from its owner.
async fn phase(invites: &Invites) -> Option<InvitePhase> {
    let invite = invites.read().await.expect("the owner serves");
    invite.map(|i| i.phase().clone())
}

/// specs/01-pairing.md, Invariant 3: concurrent valid requests, one winner.
#[tokio::test]
async fn pair_secret_is_single_use() {
    let log = Log::default();
    let (mut srv, _invites) = server(&log, false);
    srv.set_invite(waiting());
    with_deck(srv, |tx| async move {
        let conns: Vec<_> = (2..6)
            .map(|seed| dial(&tx, id(seed), secret(), Script::Request))
            .collect();
        let mut ok = 0;
        for (slot, task) in conns {
            match task.await.unwrap() {
                Some(Message::PairOk { .. }) => ok += 1,
                other => {
                    assert_eq!(other, None);
                    assert_eq!(closed(&slot), Some(CloseReason::Refused));
                }
            }
        }
        assert_eq!(ok, 1);
    })
    .await;
    let saves = log
        .lock()
        .unwrap()
        .iter()
        .filter(|l| l.starts_with("saved"))
        .count();
    assert_eq!(saves, 1);
}

/// specs/01-pairing.md, Invariant 5.
#[tokio::test]
async fn an_unknown_node_outside_waiting_is_refused() {
    let log = Log::default();
    let (srv, invites) = server(&log, false);
    with_deck(srv, |tx| async move {
        // No invite at all.
        let (none, _t) = dial(&tx, id(3), secret(), Script::Silent);
        srv_refused(&none).await;
        // An invite still registering: no code shown, nothing served.
        invites.set(PendingInvite::new(secret())).await.unwrap();
        let (slot, _t) = dial(&tx, id(4), secret(), Script::Silent);
        srv_refused(&slot).await;
    })
    .await;
    assert!(log.lock().unwrap().is_empty());
}

/// Waits a few scheduler turns for `slot` to be refused; no timer fires meanwhile.
async fn srv_refused(slot: &Closed) {
    for _ in 0..50 {
        if closed(slot).is_some() {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(closed(slot), Some(CloseReason::Refused));
}

/// specs/01-pairing.md, Invariant 7.
#[tokio::test]
async fn a_known_worker_can_pair_again() {
    let log = Log::default();
    let (srv, invites) = server(&log, false);
    with_deck(srv, |tx| async move {
        for _ in 0..2 {
            invites.set(waiting()).await.unwrap();
            let (_slot, task) = dial(&tx, id(2), secret(), Script::Request);
            assert!(matches!(task.await.unwrap(), Some(Message::PairOk { .. })));
        }
    })
    .await;
    let saves = log
        .lock()
        .unwrap()
        .iter()
        .filter(|l| l.starts_with("saved"))
        .count();
    assert_eq!(saves, 2);
}

/// specs/01-pairing.md, Invariant 9.
#[tokio::test]
async fn a_ninth_pairing_connection_is_refused() {
    let log = Log::default();
    let (mut srv, _invites) = server(&log, false);
    srv.set_invite(waiting());
    with_deck(srv, |tx| async move {
        let first: Vec<_> = (0..MAX_PAIRING_CONNS)
            .map(|_| dial(&tx, id(3), secret(), Script::Silent))
            .collect();
        let (ninth, _t) = dial(&tx, id(4), secret(), Script::Silent);
        srv_refused(&ninth).await;
        assert!(
            first.iter().all(|(slot, _)| closed(slot).is_none()),
            "eight are served"
        );
    })
    .await;
}

/// specs/01-pairing.md, rule 4: no `PairRequest` within `PAIR_TIMEOUT` is refused.
#[tokio::test(start_paused = true)]
async fn a_silent_connection_is_refused_after_the_pair_timeout() {
    let log = Log::default();
    let (mut srv, _invites) = server(&log, false);
    srv.set_invite(waiting());
    with_deck(srv, |tx| async move {
        let (slot, _t) = dial(&tx, id(3), secret(), Script::Silent);
        tokio::time::sleep(PAIR_TIMEOUT - Duration::from_millis(10)).await;
        assert_eq!(closed(&slot), None);
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(closed(&slot), Some(CloseReason::Refused));
        let (_slot, task) = dial(&tx, id(2), secret(), Script::Request);
        assert!(
            matches!(task.await.unwrap(), Some(Message::PairOk { .. })),
            "still waiting"
        );
    })
    .await;
}

#[tokio::test]
async fn a_failed_save_refuses_and_ends_the_invite() {
    let log = Log::default();
    let (mut srv, invites) = server(&log, true);
    srv.set_invite(waiting());
    with_deck(srv, |tx| async move {
        let (slot, task) = dial(&tx, id(2), secret(), Script::Request);
        assert_eq!(task.await.unwrap(), None);
        assert_eq!(closed(&slot), Some(CloseReason::Refused));
        assert_eq!(
            phase(&invites).await,
            Some(InvitePhase::Ended("deck.workers_write".to_owned()))
        );
    })
    .await;
    assert!(log.lock().unwrap().is_empty(), "no paired event");
}

/// specs/01-pairing.md, Invariant 11 and rule 8: the contact must name the TLS NodeId.
#[tokio::test]
async fn a_contact_for_another_node_is_refused() {
    let log = Log::default();
    let (mut srv, invites) = server(&log, false);
    srv.set_invite(waiting());
    with_deck(srv, |tx| async move {
        let (slot, task) = dial(&tx, id(2), secret(), Script::OtherContact);
        assert_eq!(task.await.unwrap(), None, "no PairOk");
        assert_eq!(closed(&slot), Some(CloseReason::Refused));
        let phase = phase(&invites).await;
        assert_eq!(phase, Some(InvitePhase::Waiting), "the secret stays unused");
    })
    .await;
    assert!(log.lock().unwrap().is_empty(), "nothing saved");
}
