#![doc = include_str!("../README.md")]

use lattice_link_contract::{DatagramEvent, DatagramIo, LinkIoError, SendOutcome, Transmit};
use lattice_relay::{RelayFrame, RelayPeerId, RelayServerEngine};

/// Generic relay-server wiring over raw datagram I/O.
#[derive(Debug)]
pub struct RelayServer<D: DatagramIo, P> {
    io: D,
    engine: RelayServerEngine<P>,
}

impl<D, P> RelayServer<D, P>
where
    D: DatagramIo,
    P: RelayPeerId,
{
    /// Creates relay wiring from a raw datagram link.
    #[must_use]
    pub const fn new(io: D, engine: RelayServerEngine<P>) -> Self {
        Self { io, engine }
    }

    /// Relay server engine.
    #[must_use]
    pub const fn engine(&self) -> &RelayServerEngine<P> {
        &self.engine
    }

    /// Moves all currently available datagrams through the relay engine.
    pub fn pump(&mut self) -> Result<usize, LinkIoError> {
        let mut handled: usize = 0;
        loop {
            let event = match self.io.try_recv()? {
                Some(event) => event,
                None => break,
            };
            let DatagramEvent::Datagram { from, bytes } = event else {
                continue;
            };
            let Ok(frame) = RelayFrame::<P>::decode(&bytes) else {
                continue;
            };
            for action in self.engine.handle(from, frame) {
                let transmit = Transmit::new(action.to(), action.bytes().clone());
                if matches!(self.io.try_send(&transmit), Ok(SendOutcome::Sent)) {
                    handled = handled.saturating_add(1);
                }
            }
        }
        Ok(handled)
    }
}
