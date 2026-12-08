use lattice_link_contract::{NodeId, PeerLink};
use lattice_reliable_contract::{ReliableError, ReliableTransport};

use crate::conn::QuicConn;

/// QUIC reliable transport generic over an authenticated peer link.
///
/// The QUIC state machine is intentionally not implemented in this skeleton.
/// This type proves the composition boundary: it can own any [`PeerLink`]
/// without knowing whether that link is UDP-backed or loopback-backed.
#[derive(Debug)]
pub struct ReliableQuic<L: PeerLink> {
    link: L,
}

impl<L: PeerLink> ReliableQuic<L> {
    /// Creates the transport shell over `link`.
    #[must_use]
    pub const fn new(link: L) -> Self {
        Self { link }
    }

    /// Peer link used by this transport.
    #[must_use]
    pub const fn link(&self) -> &L {
        &self.link
    }

    /// Mutable peer link for the single owner driver.
    pub const fn link_mut(&mut self) -> &mut L {
        &mut self.link
    }

    /// Consumes the transport and returns its peer link.
    #[must_use]
    pub fn into_link(self) -> L {
        self.link
    }
}

impl<L> ReliableTransport for ReliableQuic<L>
where
    L: PeerLink,
{
    type Conn = QuicConn;

    fn connect(
        &self,
        _peer: NodeId,
    ) -> impl std::future::Future<Output = Result<Self::Conn, ReliableError>> + Send {
        std::future::ready(Err(ReliableError::Unimplemented))
    }

    fn accept(
        &self,
    ) -> impl std::future::Future<Output = Result<(NodeId, Self::Conn), ReliableError>> + Send {
        std::future::ready(Err(ReliableError::Unimplemented))
    }

    fn local_id(&self) -> NodeId {
        self.link.local_id()
    }

    fn shutdown(&self) -> impl std::future::Future<Output = ()> + Send {
        std::future::ready(())
    }

    fn network_changed(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_link_contract::{CallId, Contact, LinkInput, LinkOutput, LinkStatus};

    struct DummyLink;

    impl PeerLink for DummyLink {
        fn local_id(&self) -> NodeId {
            NodeId::from_bytes([5; 32])
        }
        fn handle(&mut self, _now: std::time::Duration, _wall_ms: u64, _input: LinkInput) {}
        fn poll_output(&mut self) -> Option<LinkOutput> {
            None
        }
        fn open(
            &mut self,
            _now: std::time::Duration,
            _wall_ms: u64,
            _peer: NodeId,
            _contact: Contact,
        ) -> Result<CallId, lattice_link_contract::LinkError> {
            Ok(CallId::new(1))
        }
        fn send(
            &mut self,
            _now: std::time::Duration,
            _wall_ms: u64,
            _peer: NodeId,
            _bytes: &[u8],
        ) -> Result<(), lattice_link_contract::LinkError> {
            Ok(())
        }
        fn deadline(&self) -> Option<std::time::Duration> {
            None
        }
    }

    #[test]
    fn shell_exposes_owned_link() {
        let mut reliable = ReliableQuic::new(DummyLink);
        assert_eq!(reliable.link().local_id(), reliable.local_id(), "case=link");
        reliable
            .link_mut()
            .handle(std::time::Duration::ZERO, 0, LinkInput::IoReady);
        let _link = reliable.into_link();
        assert_eq!(
            LinkStatus::Closed,
            LinkStatus::Closed,
            "case=contract_types"
        );
    }
}
