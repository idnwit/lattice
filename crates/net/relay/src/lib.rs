#![doc = include_str!("../README.md")]

mod client;
mod server;
mod types;
mod wire;

pub use client::{RelayClientEngine, RelayClientOutput};
pub use server::RelayServerEngine;
pub use types::{
    BoxedRelaySigner, DEFAULT_MAX_DISCOVERY_ATTEMPTS, DEFAULT_MAX_DISCOVERY_TARGETS,
    DEFAULT_MAX_PAYLOAD_BYTES, DEFAULT_MAX_PENDING_CHALLENGES, DEFAULT_MAX_REGISTRATIONS,
    NonceFill, RELAY_CHALLENGE_TTL, RELAY_CONNECT_RETRY, RELAY_DISCOVERY_RETRY, RELAY_KEEPALIVE,
    RELAY_NONCE_BYTES, RELAY_REGISTRATION_TTL, RELAY_SIGNATURE_BYTES, RejectAllVerifier,
    RelayClientConfig, RelayPeerId, RelayServerConfig, RelaySigner, RelayTransmit, RelayVerifier,
    VerifyDecision, ZeroNonceFill,
};
pub use wire::{ConnectRejectReason, DiscoveryResult, RelayFrame, RelayWireError};
