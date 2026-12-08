use lattice_link_contract::DatagramEvent;
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};

use crate::io::LoopbackIo;

#[derive(Debug)]
pub(crate) struct Packet {
    pub(crate) to: SocketAddr,
    pub(crate) event: DatagramEvent,
}

/// Deterministic in-memory network for loopback links.
#[derive(Debug)]
pub struct LoopbackNetwork {
    tx: SyncSender<Packet>,
    rx: Receiver<Packet>,
    endpoints: BTreeMap<SocketAddr, SyncSender<DatagramEvent>>,
}

impl LoopbackNetwork {
    /// Creates a network with bounded queues.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        let (tx, rx) = sync_channel(capacity);
        Self {
            tx,
            rx,
            endpoints: BTreeMap::new(),
        }
    }

    /// Binds one endpoint and returns its datagram link.
    #[must_use]
    pub fn bind(&mut self, endpoint: SocketAddr, capacity: usize) -> LoopbackIo {
        let (tx, rx) = sync_channel(capacity);
        self.endpoints.insert(endpoint, tx);
        LoopbackIo::new(endpoint, rx, self.tx.clone())
    }

    /// Moves all currently queued packets to their destination inboxes.
    pub fn pump(&mut self) -> usize {
        let mut moved: usize = 0;
        loop {
            let packet = match self.rx.try_recv() {
                Ok(packet) => packet,
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            };
            if let Some(endpoint) = self.endpoints.get(&packet.to)
                && endpoint.try_send(packet.event).is_ok()
            {
                moved = moved.saturating_add(1);
            }
        }
        moved
    }
}
