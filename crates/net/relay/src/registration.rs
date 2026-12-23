//! The worker side: keep one signed registration alive at one relay (CX-17, CX-62).

use crate::types::{
    RELAY_KEEPALIVE, RELAY_NONCE_BYTES, RELAY_REGISTER_RETRY, RELAY_SIGNATURE_BYTES, RelayPeerId,
    RelaySigner, RelayTransmit,
};
use crate::wire::RelayFrame;
use std::net::SocketAddr;
use std::time::Duration;

/// Sans-IO worker registration.
///
/// It never stops registering (CX-62), so it returns by itself after a relay
/// restart or an address change. Time is an input, transmits are results.
#[derive(Debug)]
pub struct RelayRegistration<P, S> {
    peer: P,
    signer: S,
    relay: SocketAddr,
    nonce: [u8; RELAY_NONCE_BYTES],
    signature: [u8; RELAY_SIGNATURE_BYTES],
    signed: bool,
    registered: bool,
    awaiting: bool,
    observed: Option<SocketAddr>,
    last_sent: Duration,
    next: Duration,
}

impl<P: RelayPeerId, S: RelaySigner> RelayRegistration<P, S> {
    /// A registration of `peer` at `relay`, due at once.
    #[must_use]
    pub fn new(peer: P, relay: SocketAddr, signer: S) -> Self {
        Self {
            peer,
            signer,
            relay,
            nonce: [0; RELAY_NONCE_BYTES],
            signature: [0; RELAY_SIGNATURE_BYTES],
            signed: false,
            registered: false,
            awaiting: true,
            observed: None,
            last_sent: Duration::ZERO,
            next: Duration::ZERO,
        }
    }

    /// The relay this registers at.
    #[must_use]
    pub const fn relay(&self) -> SocketAddr {
        self.relay
    }

    /// Whether the relay answered a signed register since the last reset.
    #[must_use]
    pub const fn is_registered(&self) -> bool {
        self.registered
    }

    /// The address the relay observes (CX-30).
    #[must_use]
    pub const fn observed(&self) -> Option<SocketAddr> {
        self.observed
    }

    /// When the next register is due.
    #[must_use]
    pub const fn deadline(&self) -> Duration {
        self.next
    }

    /// Sends the register that is due at `now`, if any.
    pub fn tick(&mut self, now: Duration) -> Option<RelayTransmit> {
        (now >= self.next).then(|| self.send(now))
    }

    /// Drops what the network change made doubtful and registers at once.
    pub fn reset(&mut self, now: Duration) -> RelayTransmit {
        self.registered = false;
        self.send(now)
    }

    /// Takes one datagram from `from`; only the relay's challenge matters.
    ///
    /// A nonce that is not signed yet is signed and sent at once (CX-17).
    pub fn handle(
        &mut self,
        from: SocketAddr,
        frame: &RelayFrame<P>,
        now: Duration,
    ) -> Option<RelayTransmit> {
        let RelayFrame::Challenge { nonce, observed } = frame else {
            return None;
        };
        if from != self.relay {
            return None;
        }
        self.observed = Some(*observed);
        if !self.signed || *nonce != self.nonce {
            self.nonce = *nonce;
            self.signature = self.signer.sign_nonce(nonce);
            self.signed = true;
            return Some(self.send(now));
        }
        self.registered = true;
        self.awaiting = false;
        self.next = self.last_sent.saturating_add(RELAY_KEEPALIVE);
        None
    }

    fn send(&mut self, now: Duration) -> RelayTransmit {
        self.last_sent = now;
        self.awaiting = true;
        self.next = now.saturating_add(RELAY_REGISTER_RETRY);
        let frame = RelayFrame::Register {
            peer: self.peer.clone(),
            nonce: self.nonce,
            signature: self.signature,
        };
        RelayTransmit::new(self.relay, frame.encode())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Registration = RelayRegistration<[u8; 32], fn(&[u8; 32]) -> [u8; 64]>;

    fn sign(nonce: &[u8; 32]) -> [u8; 64] {
        let mut signature = [0; 64];
        signature[..32].copy_from_slice(nonce);
        signature
    }

    fn relay() -> SocketAddr {
        SocketAddr::from(([10, 0, 0, 1], 7_000))
    }

    fn challenge(byte: u8) -> RelayFrame<[u8; 32]> {
        RelayFrame::Challenge {
            nonce: [byte; 32],
            observed: SocketAddr::from(([10, 0, 0, 2], 2)),
        }
    }

    fn registration() -> Registration {
        RelayRegistration::new([1; 32], relay(), sign as fn(&[u8; 32]) -> [u8; 64])
    }

    #[test]
    fn a_new_nonce_is_signed_at_once_and_an_answer_waits_a_keepalive() {
        let mut registration = registration();
        assert!(registration.tick(Duration::ZERO).is_some(), "case=eager");
        assert!(
            registration.tick(Duration::ZERO).is_none(),
            "case=not_twice"
        );
        let sent = registration.handle(relay(), &challenge(5), Duration::ZERO);
        assert!(sent.is_some(), "case=cx_17_signed_at_once");
        assert!(!registration.is_registered());
        assert!(
            registration
                .handle(relay(), &challenge(5), Duration::ZERO)
                .is_none()
        );
        assert!(registration.is_registered(), "case=answered");
        assert_eq!(registration.deadline(), RELAY_KEEPALIVE);
        assert!(
            registration.tick(RELAY_KEEPALIVE).is_some(),
            "case=keepalive"
        );
    }

    #[test]
    fn an_unanswered_register_repeats_every_second() {
        let mut registration = registration();
        registration.tick(Duration::ZERO);
        for step in 1..5 {
            let now = RELAY_REGISTER_RETRY * step;
            assert!(registration.tick(now).is_some(), "case=retry/{step}");
        }
    }

    #[test]
    fn a_challenge_from_elsewhere_is_ignored() {
        let mut registration = registration();
        let other = SocketAddr::from(([10, 0, 0, 9], 9));
        assert!(
            registration
                .handle(other, &challenge(5), Duration::ZERO)
                .is_none()
        );
        assert_eq!(registration.observed(), None);
    }
}
