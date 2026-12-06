//! The identity a connect proves with, and the signed request (15-link.md › Connection
//! layer, rules 2–4 and 6).

use std::fmt;

use lattice_key::{NodeId, NodeKey, Signature};
use lattice_sync_proto::{PairId, PairKey, PairMac};

/// Context of an ed25519 signature by the deck key, so it signs nothing else by accident.
const DECK_CONTEXT: &[u8] = b"lattice/1 request";
/// Context of the keyed hash under the pair-key.
const MAC_CONTEXT: &str = "lattice/1 pair request";

/// What the caller holds to prove who it is.
pub enum Identity {
    /// The one-time pair-key of connect info, named by its pair-id. Used only to pair.
    Pair {
        /// Names the open pairing.
        pair_id: PairId,
        /// The random one-time key.
        pair_key: PairKey,
    },
    /// The deck private key. `deck_id` is the NodeId it makes: a function of the public key.
    Deck {
        /// The deck's node key.
        key: NodeKey,
    },
}

impl Identity {
    /// The pair identity of connect info.
    pub fn pair(pair_id: PairId, pair_key: PairKey) -> Self {
        Self::Pair { pair_id, pair_key }
    }

    /// The deck identity of `key`.
    pub fn deck(key: NodeKey) -> Self {
        Self::Deck { key }
    }

    /// The deck's id: its NodeId. `None` for a pair identity, which names no deck.
    pub fn deck_id(&self) -> Option<NodeId> {
        match self {
            Self::Pair { .. } => None,
            Self::Deck { key } => Some(key.node_id()),
        }
    }

    /// Signs `body` with the key this identity holds: a keyed hash under the pair-key, or an
    /// ed25519 signature by the deck key (rule 3).
    pub fn sign(&self, body: &[u8]) -> Signed {
        match self {
            Self::Pair { pair_id, pair_key } => Signed {
                sender: Sender::Pair(*pair_id),
                proof: Proof::Mac(mac(pair_key, body)),
            },
            Self::Deck { key } => Signed {
                sender: Sender::Deck(key.node_id()),
                proof: Proof::Ed25519(key.sign(&deck_message(body))),
            },
        }
    }
}

impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pair { pair_id, .. } => write!(f, "Identity::Pair({pair_id}, <redacted>)"),
            Self::Deck { key } => write!(f, "Identity::Deck({}, <redacted>)", key.node_id()),
        }
    }
}

/// Who a signed request claims to be: the id the receiver reads first, to pick the record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sender {
    /// An open pairing, by its pair-id.
    Pair(PairId),
    /// A deck, by its id (NodeId).
    Deck(NodeId),
}

/// The proof of a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Proof {
    /// Keyed hash under the pair-key.
    Mac(PairMac),
    /// ed25519 signature by the deck key.
    Ed25519(Signature),
}

/// The record the receiver loads for a [`Sender`], to check a request against.
#[derive(Debug)]
pub enum Record<'a> {
    /// The open pairing's key.
    Pair(&'a PairKey),
    /// The allowlisted deck's public key, as its NodeId.
    Deck(NodeId),
}

/// A request body's proof and the id that made it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signed {
    sender: Sender,
    proof: Proof,
}

impl Signed {
    /// The id to look the record up by.
    pub fn sender(&self) -> Sender {
        self.sender
    }

    /// The proof.
    pub fn proof(&self) -> &Proof {
        &self.proof
    }

    /// True when `body` was signed by the key `record` holds. A record of another kind than
    /// the sender's, or one for another id, fails. Compares in constant time.
    pub fn verify(&self, body: &[u8], record: &Record<'_>) -> bool {
        match (&self.sender, &self.proof, record) {
            (Sender::Pair(_), Proof::Mac(got), Record::Pair(key)) => got.matches(&mac(key, body)),
            (Sender::Deck(id), Proof::Ed25519(sig), Record::Deck(deck)) => {
                id == deck && deck.verify(&deck_message(body), sig).is_ok()
            }
            _ => false,
        }
    }
}

fn deck_message(body: &[u8]) -> Vec<u8> {
    let mut msg = Vec::with_capacity(DECK_CONTEXT.len().saturating_add(body.len()));
    msg.extend_from_slice(DECK_CONTEXT);
    msg.extend_from_slice(body);
    msg
}

pub(crate) fn mac(key: &PairKey, body: &[u8]) -> PairMac {
    let mut hasher = blake3::Hasher::new_keyed(key.as_bytes());
    hasher.update(MAC_CONTEXT.as_bytes());
    hasher.update(body);
    PairMac::new(*hasher.finalize().as_bytes())
}
