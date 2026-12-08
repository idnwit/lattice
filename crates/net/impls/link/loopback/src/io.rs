use bytes::Bytes;
use lattice_link_contract::{DatagramEvent, DatagramIo, LinkIoError, SendOutcome, Transmit};
use std::net::SocketAddr;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, TrySendError};

use crate::network::Packet;

/// In-memory nonblocking datagram link.
#[derive(Debug)]
pub struct LoopbackIo {
    local: SocketAddr,
    inbox: Receiver<DatagramEvent>,
    network: SyncSender<Packet>,
}

impl LoopbackIo {
    pub(crate) fn new(
        local: SocketAddr,
        inbox: Receiver<DatagramEvent>,
        network: SyncSender<Packet>,
    ) -> Self {
        Self {
            local,
            inbox,
            network,
        }
    }
}

impl DatagramIo for LoopbackIo {
    fn local_addr(&self) -> SocketAddr {
        self.local
    }

    fn try_recv(&mut self) -> Result<Option<DatagramEvent>, LinkIoError> {
        match self.inbox.try_recv() {
            Ok(event) => Ok(Some(event)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(LinkIoError::Closed),
        }
    }

    fn try_send(&mut self, transmit: &Transmit) -> Result<SendOutcome, LinkIoError> {
        let packet = Packet {
            to: transmit.to(),
            event: DatagramEvent::Datagram {
                from: self.local,
                bytes: Bytes::clone(transmit.bytes()),
            },
        };
        match self.network.try_send(packet) {
            Ok(()) => Ok(SendOutcome::Sent),
            Err(TrySendError::Full(_)) => Ok(SendOutcome::WouldBlock),
            Err(TrySendError::Disconnected(_)) => Err(LinkIoError::Closed),
        }
    }
}
