//! The invite of `docs/specs/core/07-pairing-invite.md`, over the simulated
//! network: a relayed worker and a deck that knows only the payload.

use super::invite::MAX_UNKNOWN_READS_PER_WINDOW;
use super::tests_sim::*;
use crate::{HybridInput, HybridOutput};
use lattice_link_contract::{Chain, PairingProof, PairingSecret, PeerName};
use std::time::Duration;

const BOUND: Duration = Duration::from_secs(20);

struct Pairing {
    sim: Sim,
    relay: usize,
    worker: usize,
    deck: usize,
}

fn secret(byte: u8) -> PairingSecret {
    PairingSecret::from_bytes([byte; 16])
}

fn name() -> PeerName {
    PeerName::new("work-laptop").expect("test name")
}

impl Pairing {
    /// A registered worker and a deck, neither knowing the other.
    fn new() -> Self {
        let mut sim = Sim::new(7);
        let relay = sim.relay(address(100, 7_000));
        let worker = sim.worker(1, address(1, 7_100), relay);
        let deck = sim.client(2, address(2, 7_200));
        sim.run(Duration::from_secs(2));
        Self {
            sim,
            relay,
            worker,
            deck,
        }
    }

    fn invite(&mut self, secret: Option<PairingSecret>) {
        let worker = self.worker;
        self.sim
            .input(worker, |now| HybridInput::Invite { now, secret });
    }

    /// What the deck's host does with a pasted payload.
    fn dial(&mut self, deck: usize, secret: Option<PairingSecret>) {
        let peer = self.sim.id(self.worker);
        let proof = secret.map(|secret| PairingProof {
            secret,
            name: name(),
        });
        self.sim
            .input(deck, |now| HybridInput::PairWith { now, peer, proof });
        let chain = Chain::relayed(address(100, 7_000));
        self.sim.add_chain(deck, self.worker, chain);
        self.sim.pin(deck, self.worker);
    }

    /// The peers the worker reported as paired since the last call.
    fn paired(&mut self) -> usize {
        let events = self.sim.events(self.worker);
        let paired = events.iter().filter(|event| match event {
            HybridOutput::Paired { peer, name: sent } => {
                assert_eq!(*sent, name(), "case=name");
                *peer == self.sim.id(self.deck)
            }
            _ => false,
        });
        paired.count()
    }

    fn worker_pins(&self, deck: usize) -> bool {
        self.sim.engine(self.worker).is_pinned(self.sim.id(deck))
    }

    fn connected(&mut self) -> bool {
        self.sim.connects_within(self.deck, self.worker, BOUND)
    }
}

#[test]
fn the_secret_pairs_an_unknown_deck_once() {
    let mut pairing = Pairing::new();
    pairing.invite(Some(secret(9)));
    pairing.dial(pairing.deck, Some(secret(9)));
    assert!(pairing.connected(), "case=connected");
    assert_eq!(pairing.paired(), 1, "case=one_report");
    let proved = pairing.sim.events(pairing.deck);
    let worker = pairing.sim.id(pairing.worker);
    assert_eq!(
        proved,
        [HybridOutput::Proved { peer: worker }],
        "case=proved"
    );
    pairing.sim.run(BOUND);
    assert_eq!(pairing.paired(), 0, "case=no_second_report");
}

#[test]
fn no_datagram_shows_the_secret_or_the_name() {
    let mut pairing = Pairing::new();
    pairing.invite(Some(secret(9)));
    pairing.dial(pairing.deck, Some(secret(9)));
    assert!(pairing.connected(), "case=connected");
    assert!(pairing.sim.sent.len() > 4, "case=captured");
    for datagram in &pairing.sim.sent {
        assert!(!datagram.windows(16).any(|w| w == [9; 16]), "case=secret");
        let shown = datagram.windows(11).any(|w| w == b"work-laptop");
        assert!(!shown, "case=name");
    }
}

#[test]
fn a_wrong_missing_replaced_or_ended_secret_lets_nobody_in() {
    type Setup = fn(&mut Pairing);
    let cases: [(&str, Setup, Option<PairingSecret>); 5] = [
        ("wrong", |p| p.invite(Some(secret(9))), Some(secret(8))),
        ("missing", |p| p.invite(Some(secret(9))), None),
        ("no_invite", |_| {}, Some(secret(9))),
        (
            "replaced",
            |p| {
                p.invite(Some(secret(9)));
                p.invite(Some(secret(8)));
            },
            Some(secret(9)),
        ),
        (
            "ended",
            |p| {
                p.invite(Some(secret(9)));
                p.invite(None);
            },
            Some(secret(9)),
        ),
    ];
    for (case, setup, offered) in cases {
        let mut pairing = Pairing::new();
        setup(&mut pairing);
        pairing.dial(pairing.deck, offered);
        assert!(!pairing.connected(), "case={case}");
        assert!(!pairing.worker_pins(pairing.deck), "case={case}_pin");
        assert_eq!(pairing.paired(), 0, "case={case}_report");
    }
}

#[test]
fn the_first_deck_holds_the_invite() {
    let mut pairing = Pairing::new();
    pairing.invite(Some(secret(9)));
    pairing.dial(pairing.deck, Some(secret(9)));
    assert!(pairing.connected(), "case=first");
    let second = pairing.sim.client(3, address(3, 7_300));
    pairing.dial(second, Some(secret(9)));
    let joined = pairing.sim.connects_within(second, pairing.worker, BOUND);
    assert!(!joined, "case=second");
    assert!(!pairing.worker_pins(second), "case=second_pin");
    assert_eq!(pairing.paired(), 1, "case=one_report");
}

#[test]
fn ending_the_invite_unpins_only_a_holder_the_host_did_not_keep() {
    for (case, keep) in [("dropped", false), ("kept", true)] {
        let mut pairing = Pairing::new();
        pairing.invite(Some(secret(9)));
        pairing.dial(pairing.deck, Some(secret(9)));
        assert!(pairing.connected(), "case={case}_connected");
        if keep {
            pairing.sim.pin(pairing.worker, pairing.deck);
        }
        pairing.invite(None);
        assert_eq!(pairing.worker_pins(pairing.deck), keep, "case={case}");
    }
}

#[test]
fn a_replayed_init_pairs_nobody_again() {
    let mut pairing = Pairing::new();
    pairing.invite(Some(secret(9)));
    pairing.dial(pairing.deck, Some(secret(9)));
    assert!(pairing.connected(), "case=connected");
    assert_eq!(pairing.paired(), 1, "case=first");
    let relay = address(100, 7_000);
    // Every relayed datagram the worker was handed, INIT included.
    let captured = pairing.sim.sent.clone();
    for bytes in &captured {
        pairing.sim.replay(pairing.worker, relay, bytes.clone());
    }
    assert_eq!(pairing.paired(), 0, "case=replay_while_open");
    pairing.invite(None);
    pairing.invite(Some(secret(8)));
    for bytes in captured {
        pairing.sim.replay(pairing.worker, relay, bytes);
    }
    assert!(!pairing.worker_pins(pairing.deck), "case=replay_after");
    assert_eq!(pairing.paired(), 0, "case=replay_after_report");
}

#[test]
fn losing_any_one_datagram_of_the_handshake_still_pairs() {
    for lost in 0..12 {
        let mut pairing = Pairing::new();
        pairing.invite(Some(secret(9)));
        pairing.sim.drop_nth = Some(lost);
        pairing.dial(pairing.deck, Some(secret(9)));
        assert!(pairing.connected(), "case=lost_{lost}");
        assert_eq!(pairing.paired(), 1, "case=lost_{lost}_report");
    }
}

#[test]
fn pairing_again_shakes_hands_at_once_in_every_case() {
    for case in ["live_session", "worker_forgot", "worker_still_pins"] {
        let mut pairing = Pairing::new();
        pairing.invite(Some(secret(9)));
        pairing.dial(pairing.deck, Some(secret(9)));
        assert!(pairing.connected(), "case={case}_first");
        pairing.sim.pin(pairing.worker, pairing.deck);
        pairing.invite(None);
        let (deck, worker) = (pairing.deck, pairing.worker);
        let peer = pairing.sim.id(worker);
        let proof = None;
        pairing
            .sim
            .input(deck, |now| HybridInput::PairWith { now, peer, proof });
        if case == "worker_forgot" {
            pairing.sim.restart_worker(worker, 1, pairing.relay);
            pairing.sim.run(Duration::from_secs(1));
        }
        if case == "worker_still_pins" {
            pairing.sim.restart_client(deck, 2);
        }
        pairing.sim.events(deck);
        pairing.sim.events(worker);
        pairing.invite(Some(secret(7)));
        let before = pairing.sim.session_index(deck, worker);
        pairing.dial(deck, Some(secret(7)));
        // No time passes: the answer needs no timer.
        let proved = pairing.sim.events(deck);
        assert_eq!(proved, [HybridOutput::Proved { peer }], "case={case}");
        assert_ne!(
            pairing.sim.session_index(deck, worker),
            before,
            "case={case}"
        );
        assert_eq!(pairing.paired(), 1, "case={case}_report");
    }
}

#[test]
fn a_flood_of_unknown_inits_never_blocks_a_live_peer() {
    let mut pairing = Pairing::new();
    pairing.invite(Some(secret(9)));
    pairing.dial(pairing.deck, Some(secret(9)));
    assert!(pairing.connected(), "case=connected");
    let engine = |pairing: &Pairing| pairing.sim.engine(pairing.worker).unknown_reads.1;
    pairing.sim.run(Duration::from_secs(2));
    pairing.sim.flood_init(pairing.worker, 400);
    assert_eq!(
        engine(&pairing),
        MAX_UNKNOWN_READS_PER_WINDOW,
        "case=bounded"
    );
    let peer = pairing.sim.id(pairing.worker);
    let proof = Some(PairingProof {
        secret: secret(9),
        name: name(),
    });
    let deck = pairing.deck;
    pairing.sim.events(deck);
    // Same window as the flood: the deck's rehandshake is still answered.
    pairing
        .sim
        .input(deck, |now| HybridInput::PairWith { now, peer, proof });
    let proved = pairing.sim.events(deck);
    assert_eq!(proved, [HybridOutput::Proved { peer }], "case=rehandshake");
}
