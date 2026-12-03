//! The relay id pins of the decks' relays, by the contact's canonical `host:port`
//! (specs/02-connectivity.md, rules 21 and 21a; D54). In memory for the life of `latticed`:
//! it dials a deck only to pair. One task owns them; pairings reach it by message
//! (.rules/architecture.md › Ownership: no locks).

use std::collections::BTreeMap;
use std::net::SocketAddr;

use lattice_key::NodeId;
use lattice_link::{LinkHandle, Reached};
use lattice_transport::{PathKind, TransportError};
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

/// Reaches `node` at `addr`, resolved from `host` (`host:port`), with the pin of `host`;
/// keeps a pin the reach learned, and drops the pin of a `host` where the node answered
/// directly (rules 19b, 21 and 21a; 16-link-handshake.md, rules 45–46).
pub(crate) async fn reach_pinned(
    link: &LinkHandle,
    pins: &Pins,
    host: &str,
    node: NodeId,
    addr: SocketAddr,
) -> Result<Reached, TransportError> {
    let pin = pins.get(host).await;
    let reached = link.reach(node, addr, pin).await?;
    let change = after_dial(reached.relay_id(), reached.kind());
    if let PinChange::Set(id) = change {
        tracing::info!(relay = %host, relay_id = %id, "relay pinned on first contact");
    }
    pins.apply(host, change).await;
    Ok(reached)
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

    /// Rule 21 on `reach`: a second reach of a `host:port` uses the pin the first one
    /// learned; the pin follows the `host:port`, not the address it resolves to; a direct
    /// answer there drops it.
    #[tokio::test]
    async fn the_pin_follows_the_host_until_a_direct_win() {
        use lattice_link::LinkConfig;
        use lattice_link::harness::UdpRelay;
        let local: SocketAddr = "127.0.0.1:0".parse().unwrap();
        let relay = UdpRelay::spawn(local, 50).await.unwrap();
        let start = |cfg| async move {
            let (parts, link) = lattice_link::bind(cfg).await.unwrap();
            let quic = lattice_quic::QuicTransport::start(parts).unwrap();
            (quic, link)
        };
        let deck_key = NodeKey::from_secret(SecretKeyBytes::new([2; 32]));
        let deck = deck_key.node_id();
        let (_deck, _deck_link) = start(LinkConfig::relay(deck_key, relay.home(), local)).await;
        let worker_key = NodeKey::from_secret(SecretKeyBytes::new([1; 32]));
        let (_worker, link) = start(LinkConfig::direct(worker_key, local).unwrap()).await;
        let pins = Pins::spawn();
        let host = "d.example:7400";
        assert_eq!(pins.get(host).await, None, "first contact");
        let first = reach_pinned(&link, &pins, host, deck, relay.addr()).await;
        assert_eq!(first.unwrap().kind(), PathKind::Relay);
        assert_eq!(pins.get(host).await, relay.home().relay_id(), "learned");
        assert_eq!(pins.get("x.example:7400").await, None, "another host");
        let again = reach_pinned(&link, &pins, host, deck, relay.addr()).await;
        assert_eq!(again.unwrap().kind(), PathKind::Relay);
        assert_eq!(pins.get(host).await, relay.home().relay_id(), "kept");
        // The same `host:port` now resolves to a direct-mode deck, which answers there.
        let lan_key = NodeKey::from_secret(SecretKeyBytes::new([3; 32]));
        let lan = lan_key.node_id();
        let (_lan, lan_link) = start(LinkConfig::direct(lan_key, local).unwrap()).await;
        let at = lan_link.local_addr();
        let direct = reach_pinned(&link, &pins, host, lan, at).await;
        assert_eq!(direct.unwrap().kind(), PathKind::Direct);
        assert_eq!(pins.get(host).await, None, "first contact again");
    }
}
