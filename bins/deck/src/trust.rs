//! The link's trusted set follows the paired workers, `deck/workers` (15-link.md › Handle;
//! 16-link-handshake.md, rules 14, 32). No NSH: [`crate::net::DeckNet`] owns the list and
//! tells it each pairing.

use lattice_deck_core::{DeckFiles, PairedWorker};
use lattice_key::NodeId;
use lattice_link::{LinkHandle, Trusted};
use tokio::sync::watch;

/// The paired workers' NodeIds in `files`; `None` when the list cannot be read.
pub(crate) fn paired(files: &DeckFiles) -> Option<Vec<NodeId>> {
    match files.workers() {
        Ok(list) => Some(list.workers().iter().map(PairedWorker::id).collect()),
        Err(e) => {
            tracing::warn!(kind = %e.kind(), code = "deck.workers_read", "worker list unread; trust kept");
            None
        }
    }
}

/// Rereads the paired workers into `list`; an unreadable list keeps the last one.
pub(crate) fn reread(files: &DeckFiles, list: &watch::Sender<Vec<NodeId>>) {
    if let Some(now) = paired(files) {
        list.send_if_modified(|old| {
            let changed = *old != now;
            *old = now;
            changed
        });
    }
}

/// Pushes `list` to the link's trusted set at start and on every change. Returns once the
/// node or the list's owner is gone.
pub(crate) async fn follow(link: LinkHandle, mut list: watch::Receiver<Vec<NodeId>>) {
    loop {
        // The guard ends with this statement, before any await.
        let workers = list.borrow_and_update().clone();
        let count = workers.len();
        match link.trust(workers).await {
            Ok(Trusted::Replaced) => tracing::debug!(count, "trusted workers replaced"),
            Ok(Trusted::OverCap) => tracing::warn!(
                code = "link.trust_over_cap",
                count,
                "too many paired workers to trust; the link keeps the previous set"
            ),
            Err(_) => return,
        }
        if list.changed().await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_key::{NodeKey, SecretKeyBytes};
    use lattice_link::{LinkCall, LinkConfig, LinkPort, LinkReply, PortCall};
    use lattice_sync_proto::Contact;
    use std::time::Duration;

    fn worker(seed: u8) -> PairedWorker {
        let id = NodeKey::from_secret(SecretKeyBytes::new([seed; 32])).node_id();
        PairedWorker {
            contact: Contact::new(id, "10.0.0.2:7441".parse().unwrap()),
            name: format!("w{seed}"),
        }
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

    /// 15-link.md › Handle: the full paired list at start and after each pairing.
    #[tokio::test]
    async fn the_trusted_set_follows_the_paired_workers() {
        let dir = std::env::temp_dir().join(format!("deck-trust-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&dir));
        let files = DeckFiles::at(dir.clone()).unwrap();
        files.add_worker(&worker(2)).unwrap();
        let (list, rx) = watch::channel(paired(&files).unwrap());
        let cfg =
            LinkConfig::direct(files.node_key().unwrap(), "127.0.0.1:0".parse().unwrap()).unwrap();
        let (mut parts, link) = lattice_link::bind(cfg).await.unwrap();
        tokio::spawn(follow(link, rx));

        assert_eq!(
            next_trust(&mut parts.port).await,
            vec![worker(2).id()],
            "at start"
        );
        files.add_worker(&worker(3)).unwrap();
        reread(&files, &list);
        let mut both = vec![worker(2).id(), worker(3).id()];
        both.sort();
        assert_eq!(next_trust(&mut parts.port).await, both, "after a pairing");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
