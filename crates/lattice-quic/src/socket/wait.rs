//! Dials wait for a registration: the home relay's, or one at the target's relay
//! (01-transport.md, Connect sequence step 3; specs/02-connectivity.md, rule 23).

use super::{MagicSocket, lock};
use lattice_key::NodeId;
use lattice_relay_proto::IdError;
use lattice_transport::TransportError;
use std::net::SocketAddr;
use std::time::Duration;

/// How a wait for one registration ended.
enum Ready {
    /// Registered, with the relay id in use.
    Yes(Option<NodeId>),
    /// Not yet.
    No,
    /// Never: stopped, or gone.
    Failed(TransportError),
}

impl MagicSocket {
    /// Waits until the home registration holds, at most `limit`.
    pub(crate) async fn wait_home(&self, limit: Duration) -> Result<(), TransportError> {
        let home = lock(&self.relays).home_addr();
        self.wait_relay(home, None, limit).await
    }

    /// Registers at a dial target's relay `addr` with key `relay_id`, unless registered
    /// there already, and waits for it at most `limit` (Connect sequence step 3). Routes
    /// `peer` through it. On success the caller holds one use: [`MagicSocket::release`].
    ///
    /// # Errors
    ///
    /// [`TransportError::RelayIdMismatch`] when a registration there holds another id, or
    /// any id mismatch was seen; else [`TransportError::Unreachable`]
    /// (specs/02-connectivity.md, rule 23).
    pub(crate) async fn dial_via(
        &self,
        peer: NodeId,
        addr: SocketAddr,
        relay_id: NodeId,
        limit: Duration,
    ) -> Result<(), TransportError> {
        lock(&self.relays)
            .acquire(addr, relay_id)
            .map_err(|_| TransportError::RelayIdMismatch)?;
        self.wake.notify_one();
        if let Err(e) = self.wait_relay(addr, Some(relay_id), limit).await {
            self.release(addr);
            return Err(e);
        }
        lock(&self.relays).route(peer, addr);
        Ok(())
    }

    /// Gives back a use taken by [`MagicSocket::dial_via`]: the connection closed.
    pub(crate) fn release(&self, addr: SocketAddr) {
        lock(&self.relays).release(addr);
        self.changes.send_replace(());
    }

    /// Waits until the registration at `addr` holds, at most `limit`. `want`: the id the
    /// peer's address holds; a registration with another id fails the wait.
    async fn wait_relay(
        &self,
        addr: SocketAddr,
        want: Option<NodeId>,
        limit: Duration,
    ) -> Result<(), TransportError> {
        let mut rx = self.changes.subscribe();
        let wait = async {
            loop {
                // Mark seen first, then look: a change after the look wakes `changed`.
                drop(rx.borrow_and_update());
                match self.ready(addr) {
                    Ready::Yes(id) if want.is_some_and(|w| id != Some(w)) => {
                        return Err(TransportError::RelayIdMismatch);
                    }
                    Ready::Yes(_) => return Ok(()),
                    Ready::Failed(e) => return Err(e),
                    Ready::No => {}
                }
                if rx.changed().await.is_err() {
                    return Err(TransportError::Closed);
                }
            }
        };
        match tokio::time::timeout(limit, wait).await {
            Ok(done) => done,
            Err(_) => Err(self.timed_out(addr)),
        }
    }

    fn ready(&self, addr: SocketAddr) -> Ready {
        let relays = lock(&self.relays);
        let Some(reg) = relays.get(addr) else {
            return Ready::Failed(TransportError::Unreachable);
        };
        let c = reg.client();
        match c.stopped() {
            Some(IdError::Mismatched) => Ready::Failed(TransportError::RelayIdMismatch),
            Some(IdError::Missing) => Ready::Failed(TransportError::Unreachable),
            None if c.is_registered() => Ready::Yes(c.relay_id()),
            None => Ready::No,
        }
    }

    /// The error of a wait that ran out: any id mismatch wins (rule 23).
    fn timed_out(&self, addr: SocketAddr) -> TransportError {
        let relays = lock(&self.relays);
        match relays.get(addr) {
            Some(reg) if reg.client().id_mismatches() > 0 => TransportError::RelayIdMismatch,
            _ => TransportError::Unreachable,
        }
    }
}
