//! The relay's memory bounds as code constants (RB-6 to RB-10, Constants table of 04-relay.md).

use lattice_link_contract::MAX_DATAGRAM;
use lattice_relay_proto::{
    DEFAULT_MAX_PAYLOAD_BYTES, DEFAULT_MAX_PENDING_CHALLENGES, DEFAULT_MAX_REGISTRATIONS,
    RELAY_KEEPALIVE, RelayServerConfig,
};
use std::time::Duration;

/// Largest count of live registrations; a new one at the bound is refused (RB-8).
pub(crate) const RELAY_MAX_REGISTRATIONS: usize = DEFAULT_MAX_REGISTRATIONS;
/// Largest count of pending connect challenges (CX-50); a new one at the bound is refused (RB-8).
pub(crate) const RELAY_MAX_PENDING_CHALLENGES: usize = DEFAULT_MAX_PENDING_CHALLENGES;
/// Largest payload copied through one forward.
pub(crate) const RELAY_MAX_PAYLOAD_BYTES: usize = DEFAULT_MAX_PAYLOAD_BYTES;
/// Largest target count of one discovery request: the relay wire's `Discover` names exactly one.
pub(crate) const RELAY_MAX_DISCOVERY_TARGETS: usize = 1;
/// Registration lifetime extended by each valid refresh.
pub(crate) const RELAY_REGISTRATION_TTL: Duration = lattice_relay_proto::RELAY_REGISTRATION_TTL;
/// Pending-challenge lifetime (CX-50).
pub(crate) const RELAY_CHALLENGE_TTL: Duration = lattice_relay_proto::RELAY_CHALLENGE_TTL;

// RB-9: every connectivity datagram fits one forward.
const _: () = assert!(RELAY_MAX_PAYLOAD_BYTES >= MAX_DATAGRAM);
// RB-10: a node refreshing every `RELAY_KEEPALIVE` never expires.
const _: () = assert!(RELAY_REGISTRATION_TTL.as_millis() > RELAY_KEEPALIVE.as_millis());

/// The engine configuration built from these constants.
pub(crate) const fn config() -> RelayServerConfig {
    RelayServerConfig {
        max_registrations: RELAY_MAX_REGISTRATIONS,
        max_pending_challenges: RELAY_MAX_PENDING_CHALLENGES,
        max_payload_bytes: RELAY_MAX_PAYLOAD_BYTES,
        registration_ttl: RELAY_REGISTRATION_TTL,
        challenge_ttl: RELAY_CHALLENGE_TTL,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engine_config_carries_every_bound() {
        // RB-9 and RB-10 are the compile-time assertions above.
        let config = config();
        assert_eq!(
            config.max_registrations, RELAY_MAX_REGISTRATIONS,
            "case=registrations"
        );
        assert_eq!(
            config.max_pending_challenges, RELAY_MAX_PENDING_CHALLENGES,
            "case=pending"
        );
        assert_eq!(
            config.max_payload_bytes, RELAY_MAX_PAYLOAD_BYTES,
            "case=payload"
        );
        assert_eq!(
            config.registration_ttl, RELAY_REGISTRATION_TTL,
            "case=registration_ttl"
        );
        assert_eq!(
            config.challenge_ttl, RELAY_CHALLENGE_TTL,
            "case=challenge_ttl"
        );
    }
}
