//! The relay id pins of the decks' relays, by the contact's canonical `host:port`
//! (specs/02-connectivity.md, rules 21 and 21a; D54). In memory for the life of `latticed`:
//! it dials a deck only to pair. One task owns them; pairings reach it by message
//! (.rules/architecture.md › Ownership: no locks).

use std::collections::BTreeMap;

use lattice_key::NodeId;
use lattice_transport::PathKind;
use tokio::sync::{mpsc, oneshot};

/// Pin requests queued at most (proposed). A sender waits for room.
const QUEUE: usize = 16;

/// What one opened dial by the dial rule means for the pin of its `host:port`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PinChange {
    /// Nothing new: the dial used the pin, or there was none to learn.
    Keep,
    /// A relay id learned on first contact through an opened dial (rule 21a).
    Set(NodeId),
    /// The node answered at that `host:port` itself: a relay pin there is wrong (rule 19a
    /// step 7).
    Drop,
}

/// Rules 19a step 7, 21 and 21a: the change after a dial opened with `learned` on `path`.
/// A dial that failed changes nothing, so a forged `COOKIE` costs that one dial.
pub(crate) fn after_dial(learned: Option<NodeId>, path: PathKind) -> PinChange {
    match (learned, path) {
        (Some(id), _) => PinChange::Set(id),
        (None, PathKind::Direct) => PinChange::Drop,
        (None, PathKind::Relay) => PinChange::Keep,
    }
}

enum Msg {
    Get(String, oneshot::Sender<Option<NodeId>>),
    Change(String, PinChange),
}

/// A handle to the pin owner task.
#[derive(Clone)]
pub(crate) struct Pins(mpsc::Sender<Msg>);

impl Pins {
    /// Starts the owner task; it ends when the last handle drops.
    pub(crate) fn spawn() -> Self {
        let (tx, mut rx) = mpsc::channel(QUEUE);
        tokio::spawn(async move {
            let mut pins = BTreeMap::new();
            while let Some(msg) = rx.recv().await {
                match msg {
                    Msg::Get(host, reply) => {
                        // A caller gone before the answer needs none.
                        let _gone = reply.send(pins.get(&host).copied());
                    }
                    Msg::Change(host, PinChange::Set(id)) => {
                        pins.insert(host, id);
                    }
                    Msg::Change(host, PinChange::Drop) => {
                        pins.remove(&host);
                    }
                    Msg::Change(_, PinChange::Keep) => {}
                }
            }
        });
        Self(tx)
    }

    /// The pin of `host` (`host:port`), if any.
    pub(crate) async fn get(&self, host: &str) -> Option<NodeId> {
        let (tx, rx) = oneshot::channel();
        self.0.send(Msg::Get(host.to_owned(), tx)).await.ok()?;
        rx.await.ok().flatten()
    }

    /// Applies `change` to the pin of `host`.
    pub(crate) async fn apply(&self, host: &str, change: PinChange) {
        if change == PinChange::Keep {
            return;
        }
        if self
            .0
            .send(Msg::Change(host.to_owned(), change))
            .await
            .is_err()
        {
            // The owner ends only with the last handle: nothing is left to pin.
            tracing::debug!("relay pin owner gone: change dropped");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_key::{NodeKey, SecretKeyBytes};

    fn id(seed: u8) -> NodeId {
        NodeKey::from_secret(SecretKeyBytes::new([seed; 32])).node_id()
    }

    /// Rules 19a step 7, 21 and 21a.
    #[test]
    fn an_opened_dial_sets_or_drops_the_pin() {
        let cases = [
            (
                "learned through a relay",
                Some(id(5)),
                PathKind::Relay,
                PinChange::Set(id(5)),
            ),
            ("pinned relay", None, PathKind::Relay, PinChange::Keep),
            ("direct win", None, PathKind::Direct, PinChange::Drop),
        ];
        for (name, learned, path, want) in cases {
            assert_eq!(after_dial(learned, path), want, "case={name}");
        }
    }

    /// Rule 21: a second dial of a `host:port` uses the pin the first one learned; the pin
    /// follows the `host:port`, not the address it resolves to; a direct win drops it.
    #[tokio::test]
    async fn the_pin_follows_the_host_until_a_direct_win() {
        let pins = Pins::spawn();
        let host = "w.example:7400";
        assert_eq!(pins.get(host).await, None, "first contact");
        pins.apply(host, after_dial(Some(id(5)), PathKind::Relay))
            .await;
        assert_eq!(pins.get(host).await, Some(id(5)));
        assert_eq!(pins.get("x.example:7400").await, None, "another host");
        pins.apply(host, after_dial(None, PathKind::Relay)).await;
        assert_eq!(pins.get(host).await, Some(id(5)), "kept");
        pins.apply(host, after_dial(None, PathKind::Direct)).await;
        assert_eq!(pins.get(host).await, None, "first contact again");
    }
}
