#![doc = include_str!("../README.md")]
#![deny(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
#![deny(clippy::cast_possible_truncation)]

mod conn;
mod path;
mod relay;

pub use conn::{CloseReason, Conn, RecvStream, SendStream, Transport, TransportError};
pub use path::{LinkStatus, PathInfo, PathKind};
pub use relay::{HomeRelay, Registration, RelayError, RelayStatus};
