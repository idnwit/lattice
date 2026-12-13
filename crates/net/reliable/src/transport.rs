use crate::error::ReliableError;
use crate::types::CloseReason;
use lattice_link_contract::NodeId;
use std::future::Future;

/// Reliable connect/accept contract over authenticated peer datagrams.
pub trait ReliableTransport: Send {
    /// Connection type.
    type Conn: ReliableConn;

    /// Opens or reuses the one connection to `peer`.
    ///
    /// Connecting to `local_id` fails immediately with `Refused` without
    /// network traffic. A pending connect fails `Closed` once shutdown begins.
    /// A connect to a peer under re-dial waits for the re-dialed connection
    /// and starts no dial of its own (RL-27).
    fn connect(
        &self,
        peer: NodeId,
    ) -> impl Future<Output = Result<Self::Conn, ReliableError>> + Send;

    /// Accepts the next inbound connection.
    ///
    /// A pending accept fails `Closed` once shutdown begins.
    fn accept(&self) -> impl Future<Output = Result<(NodeId, Self::Conn), ReliableError>> + Send;

    /// Local node identity.
    fn local_id(&self) -> NodeId;

    /// Gracefully closes all connections.
    fn shutdown(&self) -> impl Future<Output = ()> + Send;

    /// Tells the transport that OS networking changed.
    fn network_changed(&self);
}

/// One reliable connection to one peer.
pub trait ReliableConn: Send {
    /// Send half of a bidirectional stream.
    type Send: ReliableSendStream;
    /// Receive half of a bidirectional stream.
    type Recv: ReliableRecvStream;

    /// Opens a bidirectional stream.
    fn open_bi(
        &self,
    ) -> impl Future<Output = Result<(Self::Send, Self::Recv), ReliableError>> + Send;

    /// Accepts a bidirectional stream opened by the peer.
    fn accept_bi(
        &self,
    ) -> impl Future<Output = Result<(Self::Send, Self::Recv), ReliableError>> + Send;

    /// Verified peer identity.
    fn remote_id(&self) -> NodeId;

    /// Closes the connection with `reason`.
    fn close(&self, reason: CloseReason);
}

/// Write half of a reliable stream.
pub trait ReliableSendStream: Send {
    /// Writes all bytes, waiting for flow control.
    fn write_all(&mut self, bytes: &[u8])
    -> impl Future<Output = Result<(), ReliableError>> + Send;

    /// Ends the stream cleanly.
    fn finish(&mut self) -> Result<(), ReliableError>;

    /// Resets the write side immediately; unsent bytes are dropped.
    ///
    /// After reset, further writes and `finish` fail with `Closed`.
    /// Resetting an already-closed or already-reset stream fails `Closed`.
    fn reset(&mut self) -> Result<(), ReliableError>;
}

/// Read half of a reliable stream.
pub trait ReliableRecvStream: Send {
    /// Reads into `buf`; `Ok(None)` means end of stream.
    fn read(
        &mut self,
        buf: &mut [u8],
    ) -> impl Future<Output = Result<Option<usize>, ReliableError>> + Send;
}
