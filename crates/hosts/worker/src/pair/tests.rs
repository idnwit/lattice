//! `pair` against a scripted deck over in-memory pipes.

#![expect(clippy::disallowed_types, reason = "test fake")]

use super::*;
use crate::allowlist::Allowlist;
use crate::decks_file::DecksFile;
use crate::policy::PeerPolicy;
use bytes::Bytes;
use lattice_key::{NodeKey, SecretKeyBytes};
use lattice_sync_proto::PairSecret;
use lattice_transport::{LinkStatus, PathInfo, PathKind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

fn id(seed: u8) -> NodeId {
    NodeKey::from_secret(SecretKeyBytes::new([seed; 32])).node_id()
}

fn invite() -> Invite {
    let contact = Contact::new(id(2), "127.0.0.1:9".parse().unwrap());
    Invite::new(contact, PairSecret::new([7; 32]))
}

fn card() -> WorkerCard {
    WorkerCard {
        name: "build-01".to_owned(),
        contact: Contact::new(id(1), "192.168.1.5:7441".parse().unwrap()),
    }
}

/// How the connection was closed, if it was.
type Closed = Arc<Mutex<Option<CloseReason>>>;

/// A connection to the scripted deck: worker → deck and deck → worker pipes.
struct Dialed(Mutex<Option<(DuplexStream, DuplexStream)>>, Closed);
struct PipeSend(Option<DuplexStream>);
/// Reads the deck's pipe; a deck that "refuses" makes reads fail with `refused`.
struct Recv(DuplexStream, Arc<Mutex<bool>>);

impl Conn for Dialed {
    type Send = PipeSend;
    type Recv = Recv;

    async fn open_bi(&self) -> Result<(PipeSend, Recv), TransportError> {
        let (w, r) = self
            .0
            .lock()
            .unwrap()
            .take()
            .ok_or(TransportError::Closed)?;
        Ok((PipeSend(Some(w)), Recv(r, Arc::new(Mutex::new(false)))))
    }

    async fn accept_bi(&self) -> Result<(PipeSend, Recv), TransportError> {
        Err(TransportError::Closed)
    }

    fn send_datagram(&self, _bytes: Bytes) -> Result<(), TransportError> {
        Err(TransportError::Closed)
    }

    async fn recv_datagram(&self) -> Result<Bytes, TransportError> {
        Err(TransportError::Closed)
    }

    fn path(&self) -> PathInfo {
        PathInfo::new(PathKind::Direct, Duration::from_millis(1))
    }

    async fn status_changed(&mut self) -> Result<LinkStatus, TransportError> {
        std::future::pending().await
    }

    fn remote_id(&self) -> NodeId {
        id(2)
    }

    fn close(&self, reason: CloseReason) {
        *self.1.lock().unwrap() = Some(reason);
    }
}

impl SendStream for PipeSend {
    async fn write_all(&mut self, bytes: &[u8]) -> Result<(), TransportError> {
        let w = self.0.as_mut().ok_or(TransportError::Closed)?;
        w.write_all(bytes)
            .await
            .map_err(|e| TransportError::Io(e.to_string()))
    }

    fn finish(&mut self) -> Result<(), TransportError> {
        self.0.take().map(drop).ok_or(TransportError::Closed)
    }
}

impl RecvStream for Recv {
    async fn read(&mut self, buf: &mut [u8]) -> Result<Option<usize>, TransportError> {
        match self.0.read(buf).await {
            // The scripted deck drops its pipe to refuse: a QUIC refusal fails reads.
            Ok(0) if !*self.1.lock().unwrap() => Err(TransportError::Refused),
            Ok(0) => Ok(None),
            Ok(n) => Ok(Some(n)),
            Err(e) => Err(TransportError::Io(e.to_string())),
        }
    }
}

/// What the scripted deck does with the request.
#[derive(Clone, Copy, PartialEq)]
enum Deck {
    /// Answers `PairOk`, then keeps the stream open.
    Ok,
    /// Refuses: closes the connection.
    Refuse,
    /// Never answers.
    Stall,
    /// Sends bytes that are no frame.
    Garble,
}

async fn deck(mut from_worker: DuplexStream, mut to_worker: DuplexStream, how: Deck) -> Message {
    let mut dec = FrameDecoder::new();
    let mut buf = vec![0u8; 1024];
    let request = loop {
        if let Some(Decoded::Message(m)) = dec.next().unwrap() {
            break m;
        }
        let n = from_worker.read(&mut buf).await.unwrap();
        assert_ne!(n, 0, "the worker sends its request");
        dec.push(&buf[..n]);
    };
    match how {
        Deck::Ok => {
            let mut wire = Vec::new();
            let ok = Message::PairOk {
                name: "minh\nmbp".to_owned(),
            };
            encode(&ok, &mut wire).unwrap();
            to_worker.write_all(&wire).await.unwrap();
            // Rule 9: the deck never closes a successful pairing connection.
            std::future::pending::<()>().await;
        }
        Deck::Refuse => drop(to_worker),
        Deck::Stall => std::future::pending::<()>().await,
        Deck::Garble => to_worker.write_all(&[0xff; 8]).await.unwrap(),
    }
    request
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lattice-pair-{name}-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs `pair` against a deck that acts as `how`. Returns the request the deck read.
async fn run(how: Deck, path: &Path) -> (Result<PairedDeck, PairError>, Option<Message>, Closed) {
    let (worker_w, deck_r) = tokio::io::duplex(4096);
    let (deck_w, worker_r) = tokio::io::duplex(4096);
    let closed = Closed::default();
    let conn = Dialed(Mutex::new(Some((worker_w, worker_r))), closed.clone());
    let deck = tokio::spawn(deck(deck_r, deck_w, how));
    // `latticed` saves through its worker-files owner; here the test owns the file.
    let path = path.to_owned();
    let save = |deck: PairedDeck| async move {
        let add = move || DecksFile::new(path).add(deck.id, &deck.name);
        tokio::task::spawn_blocking(add)
            .await
            .map_err(std::io::Error::other)?
    };
    let deadline = Instant::now() + lattice_sync_proto::PAIR_TIMEOUT;
    let res = pair(&conn, &invite(), &card(), save, deadline).await;
    let seen = if matches!(how, Deck::Ok | Deck::Stall) {
        deck.abort();
        None
    } else {
        deck.await.ok()
    };
    (res, seen, closed)
}

fn listed(path: &Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|t| Allowlist::parse(&t).contains(&id(2)))
}

/// specs/01-pairing.md, rules 8 and 11.
#[tokio::test]
async fn pair_ok_writes_the_allowlist_then_closes_generically() {
    let dir = scratch("ok");
    let path = dir.join("decks");
    let (res, _, closed) = run(Deck::Ok, &path).await;
    let want = PairedDeck {
        id: id(2),
        name: "minh mbp".to_owned(),
    };
    assert_eq!(res, Ok(want));
    assert!(listed(&path));
    assert_eq!(*closed.lock().unwrap(), Some(CloseReason::Done));
    std::fs::remove_dir_all(dir).unwrap();
}

/// specs/01-pairing.md, rule 8: the first and only frame is `PairRequest`.
#[tokio::test]
async fn the_request_carries_the_secret_name_and_contact() {
    let dir = scratch("request");
    let (_, seen, _) = run(Deck::Refuse, &dir.join("decks")).await;
    let want = Message::PairRequest {
        secret: invite().secret().clone(),
        name: card().name,
        contact: card().contact,
    };
    assert_eq!(seen, Some(want));
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn allowlist_survives_latticed_restart() {
    let dir = scratch("restart");
    let path = dir.join("decks");
    assert_eq!(run(Deck::Ok, &path).await.0.map(|d| d.id), Ok(id(2)));
    // A new latticed reads the file afresh.
    let (policy, follower) = PeerPolicy::allow_file(path.clone());
    // No follower: the deck is in the file read at start, so the cache answers.
    drop(follower);
    assert!(policy.permits(&id(2)).await);
    std::fs::remove_dir_all(dir).unwrap();
}

/// specs/01-pairing.md, Invariant 6.
#[tokio::test]
async fn a_refused_pairing_writes_nothing_on_the_worker() {
    let dir = scratch("refused");
    let path = dir.join("decks");
    let (res, _, _) = run(Deck::Refuse, &path).await;
    assert_eq!(res.map_err(|e| e.code()), Err("pair.denied"));
    assert!(!path.exists(), "nothing written");
    let (res, _, _) = run(Deck::Garble, &path).await;
    assert!(res.is_err());
    assert!(!path.exists(), "nothing written on garbage either");
    std::fs::remove_dir_all(dir).unwrap();
}

/// specs/01-pairing.md, rule 10.
#[tokio::test(start_paused = true)]
async fn no_pair_ok_by_the_deadline_is_a_timeout() {
    let dir = scratch("timeout");
    let path = dir.join("decks");
    let (res, _, closed) = run(Deck::Stall, &path).await;
    assert_eq!(res.map_err(|e| e.code()), Err("pair.timeout"));
    assert!(!path.exists());
    assert!(closed.lock().unwrap().is_some(), "the connection is closed");
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn a_failed_allowlist_write_is_reported() {
    let dir = scratch("nowrite");
    let path = dir.join("gone").join("decks");
    let (res, _, _) = run(Deck::Ok, &path).await;
    assert_eq!(res.map_err(|e| e.code()), Err("pair.allowlist"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn error_codes_are_stable_and_namespaced() {
    let cases = [
        (PairError::Denied, "pair.denied"),
        (PairError::Timeout, "pair.timeout"),
        (
            PairError::Transport(TransportError::IdentityMismatch),
            "transport.identity_mismatch",
        ),
        (PairError::from(TransportError::Refused), "pair.denied"),
        (PairError::Allowlist("x".to_owned()), "pair.allowlist"),
    ];
    for (e, want) in cases {
        assert_eq!(e.code(), want, "case={e:?}");
    }
}
