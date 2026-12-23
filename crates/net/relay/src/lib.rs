#![doc = include_str!("../README.md")]

mod registration;
mod server;
mod types;
mod wire;

pub use registration::RelayRegistration;
pub use server::{ClientStatus, RelayRefusal, RelayServerEngine, RelayServerOutput, WorkerStatus};
pub use types::{
    BoxedRelaySigner, DEFAULT_MAX_CLIENTS, DEFAULT_MAX_PAYLOAD_BYTES, DEFAULT_MAX_REGISTRATIONS,
    DEFAULT_MAX_REGISTRATIONS_PER_IP, NonceMac, RELAY_CHALLENGE_TTL, RELAY_FLOW_TTL,
    RELAY_KEEPALIVE, RELAY_NONCE_BYTES, RELAY_REGISTER_RETRY, RELAY_REGISTRATION_TTL,
    RELAY_SIGNATURE_BYTES, RELAY_TAG_BYTES, RelayPeerId, RelayServerConfig, RelaySigner,
    RelayTransmit, RelayVerifier, VerifyDecision, WorkerTag, worker_tag,
};
pub use wire::{RelayFrame, RelayWireError, is_relay_datagram};
