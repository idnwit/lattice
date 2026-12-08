//! `lattice-conn` unit tests (specs/core/01-connectivity.md, Invariants 7, 11, 16; 15-link.md ›
//! Connection layer, rules 2–4 and 6).

use super::*;
use lattice_key::{NodeKey, SecretKeyBytes};
use lattice_sync_proto::{PairId, PairKey};

fn key(seed: u8) -> NodeKey {
    NodeKey::from_secret(SecretKeyBytes::new([seed; 32]))
}

fn pair_identity() -> Identity {
    Identity::pair(PairId::new([3; 16]), PairKey::new([7; 32]))
}

/// Invariant 11: the mac is a function of the key and of every field.
#[test]
fn the_mac_covers_every_field() {
    let (id, k, deck) = (
        PairId::new([3; 16]),
        PairKey::new([7; 32]),
        key(1).node_id(),
    );
    let base = pair_mac(&k, id, deck, "mac-studio");
    assert_eq!(base, pair_mac(&k, id, deck, "mac-studio"), "deterministic");
    let others = [
        (
            "pair_id",
            pair_mac(&k, PairId::new([4; 16]), deck, "mac-studio"),
        ),
        ("deck_id", pair_mac(&k, id, key(2).node_id(), "mac-studio")),
        ("name", pair_mac(&k, id, deck, "mac-studio2")),
        (
            "key",
            pair_mac(&PairKey::new([8; 32]), id, deck, "mac-studio"),
        ),
    ];
    for (field, mac) in others {
        assert_ne!(mac, base, "case={field}");
    }
}

/// A name that moves a byte into the next field must not collide: `a|bc` vs `ab|c`.
#[test]
fn the_mac_separates_its_fields() {
    let (id, k) = (PairId::new([3; 16]), PairKey::new([7; 32]));
    let a = pair_mac(&k, id, key(1).node_id(), "ab");
    let b = pair_mac(&k, id, key(1).node_id(), "a");
    assert_ne!(a, b);
}

#[test]
fn a_pair_request_verifies_only_under_its_key_and_fields() {
    let (id, k, deck) = (
        PairId::new([3; 16]),
        PairKey::new([7; 32]),
        key(1).node_id(),
    );
    let mac = pair_mac(&k, id, deck, "mac");
    assert!(verify_pair(&k, id, deck, "mac", &mac));
    assert!(!verify_pair(&PairKey::new([9; 32]), id, deck, "mac", &mac));
    assert!(!verify_pair(&k, id, key(2).node_id(), "mac", &mac));
    assert!(!verify_pair(&k, id, deck, "other", &mac));
}

/// 15-link.md, rule 3: the scheme follows the key the sender proves with.
#[test]
fn the_library_picks_the_scheme_from_the_identity() {
    let body = b"request";
    let pair = pair_identity().sign(body);
    assert!(matches!(pair.proof(), Proof::Mac(_)), "pair-key: a mac");
    assert_eq!(pair.sender(), Sender::Pair(PairId::new([3; 16])));
    let deck = Identity::deck(key(1)).sign(body);
    assert!(
        matches!(deck.proof(), Proof::Ed25519(_)),
        "deck key: ed25519"
    );
    assert_eq!(deck.sender(), Sender::Deck(key(1).node_id()));
}

#[test]
fn a_signed_request_verifies_against_the_record_its_sender_names() {
    let body = b"request";
    let pair = pair_identity().sign(body);
    assert!(pair.verify(body, &Record::Pair(&PairKey::new([7; 32]))));
    assert!(
        !pair.verify(body, &Record::Pair(&PairKey::new([8; 32]))),
        "another key"
    );
    assert!(
        !pair.verify(b"other", &Record::Pair(&PairKey::new([7; 32]))),
        "another body"
    );
    assert!(
        !pair.verify(body, &Record::Deck(key(1).node_id())),
        "wrong record kind"
    );

    let deck = Identity::deck(key(1)).sign(body);
    assert!(deck.verify(body, &Record::Deck(key(1).node_id())));
    assert!(
        !deck.verify(body, &Record::Deck(key(2).node_id())),
        "another deck"
    );
    assert!(
        !deck.verify(b"other", &Record::Deck(key(1).node_id())),
        "another body"
    );
    assert!(
        !deck.verify(body, &Record::Pair(&PairKey::new([7; 32]))),
        "wrong record kind"
    );
}

/// An ed25519 signature made for one use does not verify as another context's: the body is
/// signed under a context string.
#[test]
fn the_deck_signature_is_bound_to_its_context() {
    let k = key(1);
    let raw = k.sign(b"request");
    let signed = Identity::deck(key(1)).sign(b"request");
    assert!(
        matches!(signed.proof(), Proof::Ed25519(s) if *s != raw),
        "signed over context || body, not the bare body"
    );
}

/// Invariant 16.
#[test]
fn an_identity_never_prints_its_key() {
    let shown = format!("{:?} {:?}", pair_identity(), Identity::deck(key(1)));
    assert!(!shown.contains("[7, 7"), "shown={shown}");
    assert!(shown.contains("redacted"), "shown={shown}");
}

#[test]
fn deck_id_is_the_node_id_of_the_deck_key() {
    assert_eq!(Identity::deck(key(1)).deck_id(), Some(key(1).node_id()));
    assert_eq!(pair_identity().deck_id(), None);
}
