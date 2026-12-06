//! Pairing through the host's accept loop (specs/core/01-connectivity.md, rules 7–10; Invariant 5).

use super::*;
use crate::Pairing;
use lattice_conn::pair_mac;
use lattice_sync_proto::{PairId, PairKey};

fn request(key: &PairKey) -> Message {
    Message::PairRequest {
        pair_id: PairId::new([3; 16]),
        deck_id: id(2),
        name: "mac".to_owned(),
        mac: pair_mac(key, PairId::new([3; 16]), id(2), "mac"),
    }
}

async fn pairing(saved: Arc<Mutex<Vec<NodeId>>>) -> Pairing {
    let save: crate::SaveFn = Arc::new(move |deck, _name| {
        let saved = saved.clone();
        Box::pin(async move {
            saved.lock().unwrap().push(deck);
            Ok(())
        })
    });
    let p = Pairing::spawn(save);
    p.open(
        PairId::new([3; 16]),
        PairKey::new([7; 32]),
        "build-01".to_owned(),
    )
    .await
    .unwrap();
    p
}

/// An unknown NodeId is served as a pairing while one is open: it is saved, then `PairOk`.
#[tokio::test]
async fn an_unknown_deck_pairs_while_a_pairing_is_open() {
    let saved = Arc::default();
    let p = pairing(Arc::clone(&saved)).await;
    let policy = PeerPolicy::allow_list(vec![id(9)]);
    let (deck_end, _conn, worker) = spawn_host_with(policy, Some(p.clone())).await;
    let mut deck = Deck {
        pipe: deck_end,
        dec: FrameDecoder::new(),
    };
    deck.send(request(&PairKey::new([7; 32]))).await;
    assert_eq!(
        deck.recv().await,
        Message::PairOk {
            name: "build-01".to_owned()
        }
    );
    assert_eq!(*saved.lock().unwrap(), [id(2)]);
    assert!(!p.is_open().await, "spent");
    worker.abort();
}

/// Invariant 5: with no open pairing an unknown NodeId is refused at once, as before.
#[tokio::test]
async fn an_unknown_deck_is_refused_with_no_pairing_open() {
    let saved = Arc::default();
    let p = Pairing::spawn({
        let saved: Arc<Mutex<Vec<NodeId>>> = Arc::clone(&saved);
        Arc::new(move |deck, _| {
            let saved = saved.clone();
            Box::pin(async move {
                saved.lock().unwrap().push(deck);
                Ok(())
            })
        })
    });
    let policy = PeerPolicy::allow_list(vec![id(9)]);
    let (mut deck_end, conn, worker) = spawn_host_with(policy, Some(p)).await;
    let mut buf = [0u8; 64];
    let n = tokio::time::timeout(Duration::from_secs(2), deck_end.read(&mut buf))
        .await
        .expect("refused within 2 s")
        .unwrap();
    assert_eq!(n, 0);
    assert_eq!(conn.lock().unwrap().1, Some(CloseReason::Refused));
    assert!(saved.lock().unwrap().is_empty());
    worker.abort();
}
