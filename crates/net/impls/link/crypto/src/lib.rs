#![doc = include_str!("../README.md")]

mod control;
mod entropy;
mod error;
mod hello;
mod keys;
mod record;
mod relay;
mod replay;
mod resolver;
mod session;
#[cfg(test)]
mod testkit;

pub use control::{InitiatorHandshake, NoiseControl, ResponderHandshake, is_init_len};
pub use entropy::Entropy;
pub use error::NoiseError;
pub use hello::{Hello, allocate_session_index};
pub use record::{ControlRecord, MAX_RECORD_LEN};
pub use relay::{
    RELAY_CONNECT_DOMAIN, RELAY_NONCE_BYTES, RELAY_SIGNATURE_BYTES, relay_nonce_mac,
    relay_proof_decision, relay_proof_preimage, sign_relay_proof, verify_relay_proof,
};
pub use session::ControlSession;
