//! The worker's pairing server (specs/core/01-connectivity.md, Invariants 2, 3, 5–9, 13).

#![expect(clippy::disallowed_types, reason = "test fake")]

use super::*;
use bytes::Bytes;
use lattice_conn::{Identity, pair_mac};
use lattice_key::{NodeKey, SecretKeyBytes};
use lattice_sync_proto::{Decoded, FrameDecoder, PairId, PairKey};
use lattice_transport::{LinkStatus, PathInfo, PathKind, TransportError};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

fn id(seed: u8) -> NodeId {
    NodeKey::from_secret(SecretKeyBytes::new([seed; 32])).node_id()
}

fn pid() -> PairId {
    PairId::new([3; 16])
}

fn key() -> PairKey {
    PairKey::new([7; 32])
}

/// Saved decks, in order, and whether the save should fail.
#[derive(Clone, Default)]
struct Saved(Arc<Mutex<Vec<(NodeId, String)>>>, Arc<Mutex<bool>>);

impl Saved {
    fn save(&self) -> SaveFn {
        let (list, fail) = (self.0.clone(), self.1.clone());
        Arc::new(move |deck, name| {
            let (list, fail) = (list.clone(), fail.clone());
            Box::pin(async move {
                if *fail.lock().unwrap() {
                    return Err(std::io::Error::other("disk"));
                }
                list.lock().unwrap().push((deck, name));
                Ok(())
            })
        })
    }

    fn list(&self) -> Vec<(NodeId, String)> {
        self.0.lock().unwrap().clone()
    }
}

async fn claim(p: &Pairing, deck: NodeId, name: &str, key: &PairKey) -> Result<String, PairDeny> {
    let mac = pair_mac(key, pid(), deck, name);
    p.claim(pid(), deck, name, &mac).await
}

async fn opened(saved: &Saved) -> Pairing {
    let p = Pairing::spawn(saved.save());
    p.open(pid(), key(), "build-01".to_owned()).await.unwrap();
    p
}

/// Invariant 3 and rule 9: the first valid request wins, the pair-key is then gone.
#[tokio::test]
async fn a_pair_key_is_single_use() {
    let saved = Saved::default();
    let p = opened(&saved).await;
    let k = key();
    let (a, b) = tokio::join!(
        claim(&p, id(2), "deck-a", &k),
        claim(&p, id(3), "deck-b", &k),
    );
    let wins = [&a, &b].iter().filter(|r| r.is_ok()).count();
    assert_eq!(wins, 1, "{a:?} {b:?}");
    assert_eq!(
        claim(&p, id(4), "deck-c", &key()).await,
        Err(PairDeny::NotOpen)
    );
}

/// Invariant 8: a wrong mac leaves the pairing open; a wrong pair-id and a wrong deck do not
/// spend it either.
#[tokio::test]
async fn a_wrong_mac_is_refused_and_leaves_the_pairing_open() {
    let p = opened(&Saved::default()).await;
    let bad = claim(&p, id(2), "deck", &PairKey::new([9; 32])).await;
    assert_eq!(bad, Err(PairDeny::BadMac));
    // A mac made for another deck id does not verify for this one.
    let mac = pair_mac(&key(), pid(), id(5), "deck");
    assert_eq!(
        p.claim(pid(), id(2), "deck", &mac).await,
        Err(PairDeny::BadMac)
    );
    assert_eq!(
        claim(&p, id(2), "deck", &key()).await,
        Ok("build-01".to_owned())
    );
}

#[tokio::test]
async fn an_unknown_pair_id_is_refused() {
    let p = opened(&Saved::default()).await;
    let other = PairId::new([4; 16]);
    let mac = pair_mac(&key(), other, id(2), "deck");
    assert_eq!(
        p.claim(other, id(2), "deck", &mac).await,
        Err(PairDeny::WrongPairing)
    );
    assert!(p.is_open().await, "the open pairing stays");
}

/// Invariant 8 and rule 3: the TTL ends an unused pairing.
#[tokio::test(start_paused = true)]
async fn an_expired_pair_key_is_refused() {
    let p = opened(&Saved::default()).await;
    tokio::time::advance(PAIR_TTL - Duration::from_secs(1)).await;
    assert!(p.is_open().await);
    tokio::time::advance(Duration::from_secs(1)).await;
    assert!(!p.is_open().await);
    assert_eq!(
        claim(&p, id(2), "deck", &key()).await,
        Err(PairDeny::NotOpen)
    );
}

/// Invariant 13: a new `open` replaces the pairing; a request under the old one is refused.
#[tokio::test]
async fn a_replaced_pairing_refuses_a_request_in_flight() {
    let p = opened(&Saved::default()).await;
    let old = pair_mac(&key(), pid(), id(2), "deck");
    let new_id = PairId::new([5; 16]);
    p.open(new_id, PairKey::new([8; 32]), "w".to_owned())
        .await
        .unwrap();
    assert_eq!(
        p.claim(pid(), id(2), "deck", &old).await,
        Err(PairDeny::WrongPairing)
    );
    assert!(p.is_open().await);
}

/// Invariant 13: the owner answers while connections are in flight; once it ended every call
/// fails at once.
#[tokio::test]
async fn the_owner_answers_commands_while_connections_are_in_flight() {
    let p = opened(&Saved::default()).await;
    let mut guards = Vec::new();
    for _ in 0..MAX_PAIRING_CONNS {
        guards.push(p.begin().await.unwrap());
    }
    assert!(p.is_open().await);
    assert!(p.open(pid(), key(), "x".to_owned()).await.is_ok());
    drop(guards);
}

/// Invariant 9.
#[tokio::test]
async fn a_ninth_pairing_connection_is_refused() {
    let p = opened(&Saved::default()).await;
    let mut held = Vec::new();
    for _ in 0..MAX_PAIRING_CONNS {
        held.push(p.begin().await.unwrap());
    }
    assert!(p.begin().await.is_none(), "no ninth");
    drop(held);
    tokio::task::yield_now().await;
    assert!(p.begin().await.is_some(), "room again");
}

// ---- the per-connection handler, over in-memory pipes ----

type Closed = Arc<Mutex<Option<CloseReason>>>;

/// The worker's end of a pairing connection: the deck's one bi stream.
struct PipeConn(Mutex<Option<(DuplexStream, DuplexStream)>>, Closed, NodeId);
struct PipeSend(Option<DuplexStream>);
struct PipeRecv(DuplexStream);

impl Conn for PipeConn {
    type Send = PipeSend;
    type Recv = PipeRecv;

    async fn open_bi(&self) -> Result<(PipeSend, PipeRecv), TransportError> {
        Err(TransportError::Closed)
    }

    async fn accept_bi(&self) -> Result<(PipeSend, PipeRecv), TransportError> {
        let taken = self.0.lock().unwrap().take();
        match taken {
            Some((to_deck, from_deck)) => Ok((PipeSend(Some(to_deck)), PipeRecv(from_deck))),
            None => std::future::pending().await,
        }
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
        self.2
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

impl RecvStream for PipeRecv {
    async fn read(&mut self, buf: &mut [u8]) -> Result<Option<usize>, TransportError> {
        match self.0.read(buf).await {
            Ok(0) => Ok(None),
            Ok(n) => Ok(Some(n)),
            Err(e) => Err(TransportError::Io(e.to_string())),
        }
    }
}

/// What the scripted deck sends.
enum Send {
    /// A valid request from `deck`, signed with `key`, naming `deck_id`.
    Request { deck_id: NodeId, key: PairKey },
    /// Nothing.
    Silence,
    /// Bytes that are no frame.
    Garbage,
}

struct Run {
    reply: Option<Message>,
    closed: Option<CloseReason>,
}

/// Runs `serve_pairing` for TLS peer `peer` against a scripted deck.
async fn run(p: &Pairing, peer: NodeId, send: Send) -> Run {
    let (to_deck, mut deck_in) = tokio::io::duplex(8192);
    let (mut deck_out, from_deck) = tokio::io::duplex(8192);
    let closed: Closed = Arc::default();
    let conn = PipeConn(Mutex::new(Some((to_deck, from_deck))), closed.clone(), peer);
    let bytes = match send {
        Send::Request { deck_id, key } => {
            let mut wire = Vec::new();
            let msg = Message::PairRequest {
                pair_id: pid(),
                deck_id,
                name: "mac-studio".to_owned(),
                mac: pair_mac(&key, pid(), deck_id, "mac-studio"),
            };
            encode(&msg, &mut wire).unwrap();
            Some(wire)
        }
        Send::Silence => None,
        Send::Garbage => Some(vec![0xff; 16]),
    };
    if let Some(bytes) = bytes {
        deck_out.write_all(&bytes).await.unwrap();
    }
    let serve = serve_pairing(conn, peer, p);
    let reading = async {
        let mut dec = FrameDecoder::new();
        let mut buf = [0u8; 512];
        loop {
            match dec.next() {
                Ok(Some(Decoded::Message(m))) => return Some(m),
                Ok(Some(_)) | Err(_) => return None,
                Ok(None) => {}
            }
            match deck_in.read(&mut buf).await {
                Ok(0) | Err(_) => return None,
                Ok(n) => dec.push(&buf[..n]),
            }
        }
    };
    let (_, reply) = tokio::join!(serve, reading);
    Run {
        reply,
        closed: *closed.lock().unwrap(),
    }
}

/// Invariant 2 and rule 9: the deck is saved before `PairOk`, under its NodeId.
#[tokio::test(start_paused = true)]
async fn worker_saves_before_pair_ok() {
    let saved = Saved::default();
    let p = opened(&saved).await;
    let out = run(
        &p,
        id(2),
        Send::Request {
            deck_id: id(2),
            key: key(),
        },
    )
    .await;
    assert_eq!(
        out.reply,
        Some(Message::PairOk {
            name: "build-01".to_owned()
        })
    );
    assert_eq!(saved.list(), [(id(2), "mac-studio".to_owned())]);
    assert!(!p.is_open().await, "the pair-key is dropped");
    // Used: a second deck with the same key is refused.
    let again = run(
        &p,
        id(3),
        Send::Request {
            deck_id: id(3),
            key: key(),
        },
    )
    .await;
    assert_eq!(again.reply, None);
}

/// A save that fails sends no `PairOk`, and the connection is refused.
#[tokio::test(start_paused = true)]
async fn a_failed_save_sends_no_pair_ok() {
    let saved = Saved::default();
    *saved.1.lock().unwrap() = true;
    let p = opened(&saved).await;
    let out = run(
        &p,
        id(2),
        Send::Request {
            deck_id: id(2),
            key: key(),
        },
    )
    .await;
    assert_eq!(out.reply, None);
    assert_eq!(out.closed, Some(CloseReason::Refused));
}

/// Invariants 6 and 8: every refusal closes as refused and writes nothing.
#[tokio::test(start_paused = true)]
async fn a_refused_pairing_writes_nothing() {
    let saved = Saved::default();
    let p = opened(&saved).await;
    let wrong = PairKey::new([9; 32]);
    let cases = [
        (
            "wrong mac",
            Send::Request {
                deck_id: id(2),
                key: wrong,
            },
        ),
        ("garbage", Send::Garbage),
        ("silence", Send::Silence),
    ];
    for (name, send) in cases {
        let out = run(&p, id(2), send).await;
        assert_eq!(out.reply, None, "case={name}");
        assert_eq!(out.closed, Some(CloseReason::Refused), "case={name}");
    }
    assert_eq!(saved.list(), [], "nothing saved");
    assert!(p.is_open().await, "the pairing stays open");
}

/// Invariant 7: a `deck_id` that differs from the TLS NodeId is refused and the pair-key
/// stays open.
#[tokio::test(start_paused = true)]
async fn a_deck_id_for_another_node_is_refused() {
    let saved = Saved::default();
    let p = opened(&saved).await;
    let out = run(
        &p,
        id(2),
        Send::Request {
            deck_id: id(3),
            key: key(),
        },
    )
    .await;
    assert_eq!(out.reply, None);
    assert_eq!(out.closed, Some(CloseReason::Refused));
    assert_eq!(saved.list(), []);
    assert!(p.is_open().await);
}

/// Invariant 5: with no open pairing nothing is served; the caller refuses at once.
#[tokio::test]
async fn an_unknown_node_without_a_pairing_is_refused() {
    let p = Pairing::spawn(Saved::default().save());
    assert!(!p.is_open().await);
    let out = run(
        &p,
        id(2),
        Send::Request {
            deck_id: id(2),
            key: key(),
        },
    )
    .await;
    assert_eq!(out.reply, None);
    assert_eq!(out.closed, Some(CloseReason::Refused));
}

/// The pair-key never shows in `Debug`.
#[tokio::test]
async fn the_pair_key_is_redacted_in_debug() {
    let p = opened(&Saved::default()).await;
    assert!(!format!("{p:?}").contains("[7, 7"));
    let _ = Identity::pair(pid(), key());
}
