//! The link's trusted set follows the paired decks, `worker/decks` (15-link.md › Handle;
//! 16-link-handshake.md, rules 14, 32).

use lattice_key::NodeId;
use lattice_link::{LinkHandle, Trusted};
use lattice_worker::Allowlist;
use tokio::sync::watch;

/// Pushes the decks of `paired` to the link's trusted set at start and on every change.
/// Over `MAX_TRUSTED` decks the link keeps its previous set (logged). Returns once the node
/// or the allowlist follower is gone.
pub(crate) async fn follow(link: LinkHandle, mut paired: watch::Receiver<Allowlist>) {
    loop {
        // The guard ends with this statement, before any await.
        let decks: Vec<NodeId> = paired.borrow_and_update().decks().copied().collect();
        let count = decks.len();
        match link.trust(decks).await {
            Ok(Trusted::Replaced) => tracing::debug!(count, "trusted decks replaced"),
            Ok(Trusted::OverCap) => tracing::warn!(
                code = "link.trust_over_cap",
                count,
                "too many paired decks to trust; the link keeps the previous set"
            ),
            Err(_) => return,
        }
        if paired.changed().await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_key::{NodeKey, SecretKeyBytes};
    use lattice_link::{LinkCall, LinkConfig, LinkPort, LinkReply, PortCall};
    use lattice_worker::{DecksFile, PeerPolicy};
    use std::time::Duration;

    fn id(seed: u8) -> NodeId {
        NodeKey::from_secret(SecretKeyBytes::new([seed; 32])).node_id()
    }

    /// The next trusted set the link is told, answered `Replaced`.
    async fn next_trust(port: &mut LinkPort) -> Vec<NodeId> {
        let call = tokio::time::timeout(Duration::from_secs(5), port.recv())
            .await
            .expect("a trust call within 5 s")
            .expect("a live handle");
        match call {
            PortCall::Link {
                call: LinkCall::Trust(mut set),
                reply,
            } => {
                drop(reply.send(LinkReply::Trusted(Trusted::Replaced)));
                set.sort();
                set
            }
            other => panic!("not a trust call: {other:?}"),
        }
    }

    /// 15-link.md › Handle: the full paired list at start and on every change of
    /// `worker/decks`, a pairing or a hand edit.
    #[tokio::test]
    async fn the_trusted_set_follows_the_paired_decks() {
        let dir = std::env::temp_dir().join(format!("latticed-trust-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&dir));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("decks");
        let mut file = DecksFile::new(path.clone());
        file.add(id(2), "first").unwrap();
        let (policy, follower) = PeerPolicy::allow_file(path.clone());
        tokio::spawn(follower.follow());
        let cfg = LinkConfig::direct(
            NodeKey::from_secret(SecretKeyBytes::new([1; 32])),
            "127.0.0.1:0".parse().unwrap(),
        )
        .unwrap();
        let (mut parts, link) = lattice_link::bind(cfg).await.unwrap();
        tokio::spawn(follow(link, policy.paired().unwrap()));

        assert_eq!(next_trust(&mut parts.port).await, vec![id(2)], "at start");
        file.add(id(3), "second").unwrap();
        let mut both = vec![id(2), id(3)];
        both.sort();
        assert_eq!(next_trust(&mut parts.port).await, both, "after a pairing");
        std::fs::write(&path, "").unwrap();
        assert!(
            next_trust(&mut parts.port).await.is_empty(),
            "after a revoke"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
