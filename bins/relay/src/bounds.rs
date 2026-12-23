//! The relay's memory bounds as code constants (RB-6 to RB-10, Constants table of 04-relay.md).

use lattice_link_contract::MAX_DATAGRAM;
use lattice_relay_proto::{
    DEFAULT_MAX_CLIENTS, DEFAULT_MAX_PAYLOAD_BYTES, DEFAULT_MAX_REGISTRATIONS,
    DEFAULT_MAX_REGISTRATIONS_PER_IP, RELAY_KEEPALIVE, RelayServerConfig,
};
use std::time::Duration;

/// Largest count of live registrations; a new one at the bound is refused (RB-8).
pub(crate) const RELAY_MAX_REGISTRATIONS: usize = DEFAULT_MAX_REGISTRATIONS;
/// Largest count of live registrations from one source IP (CX-77).
pub(crate) const RELAY_MAX_REGISTRATIONS_PER_IP: usize = DEFAULT_MAX_REGISTRATIONS_PER_IP;
/// Largest payload copied through one forward.
pub(crate) const RELAY_MAX_PAYLOAD_BYTES: usize = DEFAULT_MAX_PAYLOAD_BYTES;
/// Largest count of remembered clients per worker (CX-76).
pub(crate) const RELAY_MAX_CLIENTS: usize = DEFAULT_MAX_CLIENTS;
/// Registration lifetime, renewed by each valid `register`.
pub(crate) const RELAY_REGISTRATION_TTL: Duration = lattice_relay_proto::RELAY_REGISTRATION_TTL;
/// How long after its last datagram a client still receives (CX-73).
pub(crate) const RELAY_FLOW_TTL: Duration = lattice_relay_proto::RELAY_FLOW_TTL;
/// How long a nonce stays valid at most (CX-50).
pub(crate) const RELAY_CHALLENGE_TTL: Duration = lattice_relay_proto::RELAY_CHALLENGE_TTL;
/// Largest count of open HTTP connections (RB-31).
pub(crate) const RELAY_STATUS_MAX_CONNECTIONS: usize = 32;
/// Longest life of one HTTP connection, so a silent one frees its slot (RB-31).
pub(crate) const RELAY_STATUS_CONNECTION_TTL: Duration = Duration::from_secs(10);
/// Time between two reloads of the status page (RB-27).
pub(crate) const RELAY_STATUS_RELOAD: Duration = Duration::from_secs(5);

// RB-9: every connectivity datagram fits one forward.
const _: () = assert!(RELAY_MAX_PAYLOAD_BYTES >= MAX_DATAGRAM);
// RB-10: two lost registrations in a row do no harm.
const _: () = assert!(RELAY_REGISTRATION_TTL.as_millis() >= 3 * RELAY_KEEPALIVE.as_millis());

/// The engine configuration built from these constants.
pub(crate) const fn config() -> RelayServerConfig {
    RelayServerConfig {
        max_registrations: RELAY_MAX_REGISTRATIONS,
        max_registrations_per_ip: RELAY_MAX_REGISTRATIONS_PER_IP,
        max_clients: RELAY_MAX_CLIENTS,
        max_payload_bytes: RELAY_MAX_PAYLOAD_BYTES,
        registration_ttl: RELAY_REGISTRATION_TTL,
        flow_ttl: RELAY_FLOW_TTL,
        challenge_ttl: RELAY_CHALLENGE_TTL,
    }
}
