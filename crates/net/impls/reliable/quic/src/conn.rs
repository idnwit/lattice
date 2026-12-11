use crate::command::{Command, CommandSender, ConnKey, ConnTicket, Reply, StreamKey};
use crate::streams::{QuicRecvStream, QuicSendStream};
use lattice_link_contract::NodeId;
use lattice_reliable_contract::{CloseReason, ReliableConn, ReliableError};
use tokio::sync::oneshot;

/// Handle to the one QUIC connection of a peer.
#[derive(Debug, Clone)]
pub struct QuicConn {
    pub(crate) tx: CommandSender,
    pub(crate) key: ConnKey,
    pub(crate) peer: NodeId,
}

impl QuicConn {
    pub(crate) const fn new(tx: CommandSender, ticket: ConnTicket) -> Self {
        Self {
            tx,
            key: ticket.key,
            peer: ticket.peer,
        }
    }
}

impl QuicConn {
    /// Shared command round trip of `open_bi` and `accept_bi`: send the
    /// command carrying a oneshot reply, await the stream key, and build the
    /// stream-half handles for it.
    async fn stream_pair(
        &self,
        command: impl FnOnce(Reply<StreamKey>) -> Command,
    ) -> Result<(QuicSendStream, QuicRecvStream), ReliableError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(command(reply))
            .await
            .map_err(|_| ReliableError::Closed)?;
        let key = rx.await.map_err(|_| ReliableError::Closed)??;
        Ok((
            QuicSendStream::new(self.tx.clone(), key),
            QuicRecvStream::new(self.tx.clone(), key),
        ))
    }
}

impl ReliableConn for QuicConn {
    type Send = QuicSendStream;
    type Recv = QuicRecvStream;

    async fn open_bi(&self) -> Result<(Self::Send, Self::Recv), ReliableError> {
        self.stream_pair(|reply| Command::OpenBi {
            conn: self.key,
            reply,
        })
        .await
    }

    async fn accept_bi(&self) -> Result<(Self::Send, Self::Recv), ReliableError> {
        self.stream_pair(|reply| Command::AcceptBi {
            conn: self.key,
            reply,
        })
        .await
    }

    fn remote_id(&self) -> NodeId {
        self.peer
    }

    fn close(&self, reason: CloseReason) {
        // Close is deliberately fire-and-forget in the reliable contract. A full
        // bounded queue behaves like a closing transport: the connection is already
        // unusable to its caller, and owner-side shutdown will finish teardown.
        let _unused = self.tx.try_send(Command::Close {
            conn: self.key,
            reason,
        });
    }
}
