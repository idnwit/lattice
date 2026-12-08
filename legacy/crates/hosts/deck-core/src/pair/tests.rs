//! The deck's pairing round trip against a scripted worker (specs/core/01-connectivity.md, rules 5–11a;
//! Invariants 1, 2, 7, 8).

#![expect(clippy::disallowed_types, reason = "test fake")]

use super::*;
use bytes::Bytes;
use lattice_key::{NodeKey, SecretKeyBytes};
use lattice_sync_proto::{Decoded, FrameDecoder, Message, PAIR_FRAME_MAX, PairId, PairKey, encode};
use lattice_transport::{LinkStatus, PathInfo, PathKind, RecvStream, SendStream, TransportError};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

mod fake;
use fake::{Closed, FakeConn};

fn key(seed: u8) -> NodeKey {
    NodeKey::from_secret(SecretKeyBytes::new([seed; 32]))
}

fn info() -> ConnectInfo {
    let worker = Contact::new(key(9).node_id(), "192.168.1.5:7441".parse().unwrap());
    ConnectInfo::new(worker, PairId::new([3; 16]), PairKey::new([7; 32]))
}

/// What the scripted worker does with the deck's request.
#[derive(Clone, Copy, PartialEq)]
enum Script {
    /// Verifies the mac, answers `PairOk` (named with a newline, to be cleaned).
    Accept,
    /// Closes without an answer: a refusal.
    Refuse,
    /// Reads the request and never answers.
    Silent,
}

/// The worker's end: reads one `PairRequest`, checks it against `info()`, acts per `script`.
/// Returns whether the request verified.
async fn worker(
    (mut to_deck, mut from_deck): (DuplexStream, DuplexStream),
    deck: NodeId,
    script: Script,
) -> bool {
    let mut dec = FrameDecoder::with_max(PAIR_FRAME_MAX);
    let mut buf = vec![0u8; 1024];
    let request = loop {
        if let Some(Decoded::Message(m)) = dec.next().unwrap() {
            break m;
        }
        let n = from_deck.read(&mut buf).await.unwrap();
        assert!(n > 0, "the deck ended its stream with no request");
        dec.push(&buf[..n]);
    };
    let Message::PairRequest {
        pair_id,
        deck_id,
        name,
        mac,
    } = request
    else {
        panic!("not a PairRequest");
    };
    let ok = pair_id == info().pair_id()
        && deck_id == deck
        && lattice_conn::verify_pair(info().pair_key(), pair_id, deck_id, &name, &mac);
    match script {
        Script::Accept if ok => {
            let mut wire = Vec::new();
            encode(
                &Message::PairOk {
                    name: "build\n01".to_owned(),
                },
                &mut wire,
            )
            .unwrap();
            to_deck.write_all(&wire).await.unwrap();
        }
        Script::Silent => std::future::pending::<()>().await,
        Script::Accept | Script::Refuse => {}
    }
    ok
}

fn conn(deck: NodeId, script: Script) -> (FakeConn, Closed, tokio::task::JoinHandle<bool>) {
    let (w_to_d, d_from_w) = tokio::io::duplex(4096);
    let (d_to_w, w_from_d) = tokio::io::duplex(4096);
    let task = tokio::spawn(worker((w_to_d, w_from_d), deck, script));
    let closed = Closed::default();
    let conn = FakeConn {
        pipes: Mutex::new(Some((d_from_w, d_to_w))),
        closed: closed.clone(),
    };
    (conn, closed, task)
}

type Saved = Arc<Mutex<Vec<PairedWorker>>>;

fn saver(saved: &Saved) -> impl FnOnce(&PairedWorker) -> Result<(), String> + use<> {
    let saved = saved.clone();
    move |w| {
        saved.lock().unwrap().push(w.clone());
        Ok(())
    }
}

async fn never() {
    std::future::pending::<()>().await;
}

/// Invariants 2, 7, 8: the request carries the deck's NodeId as `deck_id` and a mac that
/// verifies; the worker's name is cleaned; the deck saves the worker's contact on `PairOk`.
#[tokio::test]
async fn a_paired_worker_is_saved_with_its_contact_and_cleaned_name() {
    let deck = key(1).node_id();
    let (conn, closed, task) = conn(deck, Script::Accept);
    let saved = Saved::default();
    let got = pair_worker(&conn, &info(), deck, "mac-studio", saver(&saved), never())
        .await
        .unwrap();
    assert!(task.await.unwrap(), "the worker verified deck_id and mac");
    assert_eq!(got.name, "build 01");
    assert_eq!(got.contact, *info().contact());
    assert_eq!(got.id(), key(9).node_id());
    assert_eq!(*saved.lock().unwrap(), vec![got]);
    assert_eq!(*closed.lock().unwrap(), Some(CloseReason::Done));
}

/// Invariant 2: nothing is saved before `PairOk`, or when the worker refuses.
#[tokio::test]
async fn a_refusal_saves_nothing() {
    let deck = key(1).node_id();
    let (conn, closed, task) = conn(deck, Script::Refuse);
    let saved = Saved::default();
    let err = pair_worker(&conn, &info(), deck, "mac", saver(&saved), never())
        .await
        .unwrap_err();
    assert_eq!(err, "pair.denied");
    drop(task.await);
    assert!(saved.lock().unwrap().is_empty());
    assert_eq!(*closed.lock().unwrap(), Some(CloseReason::Done));
}

/// A wrong pair-key makes a mac the worker refuses: the deck sees `pair.denied`.
#[tokio::test]
async fn a_wrong_pair_key_is_denied() {
    let deck = key(1).node_id();
    let (conn, _closed, task) = conn(deck, Script::Accept);
    let wrong = ConnectInfo::new(
        info().contact().clone(),
        info().pair_id(),
        PairKey::new([8; 32]),
    );
    let saved = Saved::default();
    let err = pair_worker(&conn, &wrong, deck, "mac", saver(&saved), never())
        .await
        .unwrap_err();
    assert_eq!(err, "pair.denied");
    assert!(!task.await.unwrap(), "the worker saw a bad mac");
    assert!(saved.lock().unwrap().is_empty());
}

/// `PAIR_TIMEOUT` ends a worker that never answers: `pair.timeout`, nothing saved.
#[tokio::test]
async fn a_silent_worker_times_out() {
    let deck = key(1).node_id();
    let (conn, closed, _task) = conn(deck, Script::Silent);
    let saved = Saved::default();
    let err = pair_worker(
        &conn,
        &info(),
        deck,
        "mac",
        saver(&saved),
        tokio::time::sleep(Duration::from_millis(50)),
    )
    .await
    .unwrap_err();
    assert_eq!(err, "pair.timeout");
    assert!(saved.lock().unwrap().is_empty());
    assert_eq!(*closed.lock().unwrap(), Some(CloseReason::Done));
}

/// A save that fails ends the pairing with its code: the deck never reports `paired`.
#[tokio::test]
async fn a_failed_save_ends_with_its_code() {
    let deck = key(1).node_id();
    let (conn, _closed, _task) = conn(deck, Script::Accept);
    let err = pair_worker(
        &conn,
        &info(),
        deck,
        "mac",
        |_: &PairedWorker| Err("deck.workers_write".to_owned()),
        never(),
    )
    .await
    .unwrap_err();
    assert_eq!(err, "deck.workers_write");
}

/// Rule 5: malformed connect info is `pair.invalid_code`; the deck connects to nothing.
#[test]
fn malformed_connect_info_is_invalid() {
    assert_eq!(
        parse_connect_info("nope!").unwrap_err(),
        "pair.invalid_code"
    );
    assert_eq!(parse_connect_info("").unwrap_err(), "pair.invalid_code");
    let good = info().encode();
    assert_eq!(parse_connect_info(&format!("  {good}\n")), Ok(info()));
}

/// Data › Pairing states (deck popup).
#[test]
fn the_popup_follows_its_states() {
    let mut p = PairPhase::Idle;
    assert!(p.begin(), "Idle → Dialing");
    assert_eq!(p, PairPhase::Dialing);
    assert!(!p.begin(), "no second Add while dialing");
    p.finish(Ok("build-01".to_owned()));
    assert_eq!(p, PairPhase::Paired("build-01".to_owned()));
    assert!(!p.begin(), "Paired is terminal");
    let mut e = PairPhase::Idle;
    assert!(e.begin());
    e.finish(Err("pair.denied".to_owned()));
    assert_eq!(e, PairPhase::Ended("pair.denied".to_owned()));
    assert!(e.begin(), "Ended → Dialing on Add");
}

/// `PairedWorker` replaces a line with the same worker NodeId (rule 11).
#[test]
fn pairing_again_replaces_the_worker_line() {
    let mut list = crate::WorkerList::default();
    let a = PairedWorker {
        contact: info().contact().clone(),
        name: "old".to_owned(),
    };
    let b = PairedWorker {
        contact: info().contact().clone(),
        name: "new".to_owned(),
    };
    list.add(a);
    list.add(b.clone());
    assert_eq!(list.workers(), [b]);
}
