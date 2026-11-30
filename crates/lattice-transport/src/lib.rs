//! L1 transport contract: how two nodes connect, as seen from above L1.
//!
//! Owner spec: `docs/architecture/01-transport.md`.
//! Nothing above L1 imports `quinn` types. Hosts (`lattice-worker`,
//! `lattice-deck-core`) use only the traits here. `lattice-quic` implements
//! them over a sans-IO node on quinn-proto.
//!
//! This crate also owns the sans-IO path-selection FSM that decides relay vs
//! direct. It runs on an injected clock, so tests are deterministic
//! (`.rules/verification.md`).
//!
//! # Usage
//!
//! ```no_run
//! use lattice_transport::{Conn, Transport};
//!
//! async fn ping<T: Transport>(t: &T, peer: lattice_key::NodeId) -> Result<(), lattice_transport::TransportError> {
//!     let conn = t.connect(peer).await?;
//!     let _path = conn.path(); // "relay · 64ms" until the direct path validates
//!     Ok(())
//! }
//! ```
//!
//! # Key items
//!
//! - [`Transport`], [`Conn`], [`SendStream`], [`RecvStream`]: the L1 boundary.
//! - [`CloseReason`]: why a node closes a connection; the peer sees [`TransportError::Refused`].
//! - [`PathInfo`], [`PathKind`]: what the status bar shows.
//! - [`LinkStatus`]: path and health of one connection, from [`Conn::status_changed`].
//! - [`PathSelector`]: relay-first, then direct, with 2 s silence fallback.
//! - [`HomeRelay`]: where a node registers.
//! - [`RelayStatus`], [`Registration`], [`RelayError`]: how one relay registration stands.

#![deny(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
#![deny(clippy::cast_possible_truncation)]

mod conn;
mod path;
mod relay;

pub use conn::{CloseReason, Conn, RecvStream, SendStream, Transport, TransportError};
pub use path::{
    DIRECT_SILENCE_FALLBACK, DUPLICATE_WINDOW, LinkStatus, PathEvent, PathInfo, PathKind,
    PathSelector,
};
pub use relay::{HomeRelay, Registration, RelayError, RelayStatus};
