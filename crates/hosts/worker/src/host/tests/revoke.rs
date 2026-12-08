//! specs/core/01-connectivity.md, Invariant 10: revocation by editing `worker/decks`.

use super::*;
use crate::allowlist::Allowlist;
use crate::decks_file::DecksFile;

/// A deleted allowlist line closes the deck's open connection as refused within 2 s.
#[tokio::test]
async fn a_deleted_allowlist_line_closes_open_connections() {
    let dir = std::env::temp_dir().join(format!("lattice-revoke-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("decks");
    DecksFile::new(path.clone()).add(id(2), "deck").unwrap();
    let (policy, follower) = PeerPolicy::allow_file(path.clone());
    let follow = tokio::spawn(follower.follow());
    let (deck_end, conn, worker) = spawn_host(policy).await;
    let mut deck = Deck {
        pipe: deck_end,
        dec: FrameDecoder::new(),
    };
    deck.send(Message::Hello {
        node_id: id(2),
        device_list_head: None,
        versions: vec![1],
    })
    .await;
    assert!(matches!(deck.recv().await, Message::Hello { .. }), "linked");
    assert_eq!(conn.lock().unwrap().1, None);

    std::fs::write(&path, Allowlist::default().to_text()).unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while conn.lock().unwrap().1.is_none() {
        assert!(tokio::time::Instant::now() < deadline, "closed within 2 s");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(conn.lock().unwrap().1, Some(CloseReason::Refused));

    // A later pairing merges into the edited file: the deleted line is never written back.
    DecksFile::new(path.clone()).add(id(3), "other").unwrap();
    let list = Allowlist::parse(&std::fs::read_to_string(&path).unwrap());
    assert!(!list.contains(&id(2)) && list.contains(&id(3)));
    worker.abort();
    follow.abort();
    std::fs::remove_dir_all(dir).unwrap();
}
