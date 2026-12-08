//! `connect`: reach a worker's contact and open the pinned connection (15-link.md ›
//! Connection layer, rules 1, 4 and 5).

use std::net::SocketAddr;

use lattice_link::LinkHandle;
use lattice_sync_proto::Contact;
use lattice_transport::{Transport, TransportError};

/// A connect failed. Never holds a key.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConnectError {
    /// The contact's host has no address of the socket's family.
    #[error("host does not resolve")]
    Unresolved,
    /// The link or the transport failed.
    #[error("transport: {}", .0.code())]
    Transport(TransportError),
}

impl ConnectError {
    /// Stable code for logs and the UI.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unresolved => "transport.unresolved",
            Self::Transport(e) => e.code(),
        }
    }
}

impl From<TransportError> for ConnectError {
    fn from(e: TransportError) -> Self {
        Self::Transport(e)
    }
}

/// Opens a connection to the worker at `target`, pinned to the NodeId the contact names.
///
/// One method for pairing and every later connect: the link's dial flow reaches the contact
/// (relay first, then direct by punch when the `direct` setting is on), then `transport`
/// connects on the session. What the caller proves with, a pair-key or the deck key, is
/// [`crate::Identity`]; the first request on the connection carries it.
///
/// # Errors
///
/// [`ConnectError`]: `transport.unresolved`, or the link's and transport's codes
/// (`transport.unreachable`, `transport.identity_mismatch`, `transport.refused`).
pub async fn connect<T: Transport>(
    link: &LinkHandle,
    transport: &T,
    target: &Contact,
) -> Result<T::Conn, ConnectError> {
    let addr = resolve(target, link.local_addr()).await?;
    link.reach(target.node(), addr).await?;
    Ok(transport.connect(target.node()).await?)
}

/// The first address, in resolver order, of the contact's `host:port` in the family of the
/// link's socket.
async fn resolve(target: &Contact, local: SocketAddr) -> Result<SocketAddr, ConnectError> {
    let at = target.at();
    let host = at.host().to_string();
    let mut addrs = tokio::net::lookup_host((host.as_str(), at.port()))
        .await
        .map_err(|_| ConnectError::Unresolved)?;
    addrs
        .find(|a| a.is_ipv4() == local.is_ipv4())
        .ok_or(ConnectError::Unresolved)
}
