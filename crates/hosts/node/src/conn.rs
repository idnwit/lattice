use crate::block_on::{block_on, block_on_deadline};
use crate::error::NodeOpError;
use crate::incoming::NodeConnIncoming;
use bytes::Bytes;
use lattice_link_contract::NodeId;
use lattice_reliable_contract::CloseReason;
use lattice_reliable_quic::{QuicConn, QuicRecvStream, QuicSendStream};
use lattice_rpc::{ChannelReader, ChannelWriter, RpcConn, RpcError, StreamedResponse};
use serde::{Serialize, de::DeserializeOwned};
use std::time::Duration;

/// Synchronous RPC connection facade used by node callers.
///
/// The facade owns only RPC stream semantics. It exposes no mutable access to
/// connectivity or QUIC transport internals.
pub struct NodeConn {
    inner: RpcConn<QuicConn>,
    incoming_taken: bool,
}

impl NodeConn {
    pub(crate) const fn new(inner: RpcConn<QuicConn>) -> Self {
        Self {
            inner,
            incoming_taken: false,
        }
    }

    /// Takes this connection's single stream of inbound calls and channels.
    ///
    /// A second call fails with [`NodeOpError::Taken`].
    pub fn incoming(&mut self) -> Result<NodeConnIncoming, NodeOpError> {
        if self.incoming_taken {
            return Err(NodeOpError::Taken);
        }
        self.incoming_taken = true;
        Ok(NodeConnIncoming::new(self.inner.conn().clone()))
    }

    /// The asynchronous RPC handle of this connection, for callers that
    /// open calls from their own executor, such as a worker's `pkg.get`
    /// toward the deck that offered the package (PP-45).
    #[must_use]
    pub fn rpc(&self) -> RpcConn<QuicConn> {
        RpcConn::new(self.inner.conn().clone())
    }

    /// The async RPC connection behind this facade, for callers that run
    /// their own executor.
    #[must_use]
    pub fn into_rpc(self) -> RpcConn<QuicConn> {
        self.inner
    }

    /// Verified remote peer identity.
    #[must_use]
    pub fn remote_id(&self) -> NodeId {
        self.inner.remote_id()
    }

    /// Performs one complete typed unary RPC call.
    ///
    /// This synchronous helper has no built-in timeout; invocation deadlines
    /// and cancellation policy belong to the calling harness or application.
    pub fn unary_call<Req, Resp>(&self, method: &str, request: &Req) -> Result<Resp, RpcError>
    where
        Req: Serialize,
        Resp: DeserializeOwned,
    {
        block_on(self.inner.unary_call(method, request))
    }

    /// Performs one typed unary RPC call with a caller-local deadline.
    ///
    /// Deadline expiry drops the local wait only; use [`Self::close`] when the
    /// probe should also tear down the wire connection after giving up.
    pub fn unary_call_with_timeout<Req, Resp>(
        &self,
        method: &str,
        request: &Req,
        timeout: Duration,
    ) -> Result<Resp, NodeOpError>
    where
        Req: Serialize,
        Resp: DeserializeOwned,
    {
        block_on_deadline(self.inner.unary_call(method, request), timeout)
            .ok_or(NodeOpError::Deadline)?
            .map_err(NodeOpError::Rpc)
    }

    /// Starts a typed streamed-response call and reads its metadata frame.
    pub fn streamed_call<Req, Meta>(
        &self,
        method: &str,
        request: &Req,
    ) -> Result<NodeStreamedResponse<Meta>, RpcError>
    where
        Req: Serialize,
        Meta: DeserializeOwned,
    {
        block_on(self.inner.streamed_call(method, request)).map(NodeStreamedResponse::new)
    }

    /// Starts a typed streamed-response call with a caller-local deadline.
    pub fn streamed_call_with_timeout<Req, Meta>(
        &self,
        method: &str,
        request: &Req,
        timeout: Duration,
    ) -> Result<NodeStreamedResponse<Meta>, NodeOpError>
    where
        Req: Serialize,
        Meta: DeserializeOwned,
    {
        block_on_deadline(self.inner.streamed_call(method, request), timeout)
            .ok_or(NodeOpError::Deadline)?
            .map(NodeStreamedResponse::new)
            .map_err(NodeOpError::Rpc)
    }

    /// Opens one registered RPC channel instance with a caller-local deadline.
    pub fn open_channel_with_timeout(
        &self,
        channel_id: u32,
        timeout: Duration,
    ) -> Result<NodeChannel, NodeOpError> {
        let channel = block_on_deadline(self.inner.open_channel(channel_id), timeout)
            .ok_or(NodeOpError::Deadline)?
            .map_err(NodeOpError::Rpc)?;
        let (writer, reader) = channel.split();
        Ok(NodeChannel {
            channel_id,
            writer,
            reader,
        })
    }

    /// Opens one registered RPC channel instance.
    pub fn open_channel(&self, channel_id: u32) -> Result<NodeChannel, RpcError> {
        let channel = block_on(self.inner.open_channel(channel_id))?;
        let (writer, reader) = channel.split();
        Ok(NodeChannel {
            channel_id,
            writer,
            reader,
        })
    }

    /// Closes the underlying reliable connection.
    ///
    /// Close is fire-and-forget, matching the reliable transport contract.
    pub fn close(&self, reason: CloseReason) {
        self.inner.close(reason);
    }
}

/// Raw payload reader of a streamed-response call.
pub struct NodeStreamedResponse<Meta> {
    inner: StreamedResponse<QuicRecvStream, Meta>,
}

impl<Meta> NodeStreamedResponse<Meta> {
    const fn new(inner: StreamedResponse<QuicRecvStream, Meta>) -> Self {
        Self { inner }
    }

    /// Metadata decoded from the first response frame.
    #[must_use]
    pub const fn metadata(&self) -> &Meta {
        self.inner.metadata()
    }

    /// Reads raw response payload bytes; `Ok(None)` means callee finish.
    pub fn read_payload(&mut self, buf: &mut [u8]) -> Result<Option<usize>, RpcError> {
        block_on(self.inner.read_payload(buf))
    }

    /// Reads raw response payload bytes with a caller-local deadline.
    pub fn read_payload_with_timeout(
        &mut self,
        buf: &mut [u8],
        timeout: Duration,
    ) -> Result<Option<usize>, NodeOpError> {
        block_on_deadline(self.inner.read_payload(buf), timeout)
            .ok_or(NodeOpError::Deadline)?
            .map_err(NodeOpError::Rpc)
    }
}

/// One synchronous RPC channel instance.
pub struct NodeChannel {
    channel_id: u32,
    writer: ChannelWriter<QuicSendStream>,
    reader: ChannelReader<QuicRecvStream>,
}

impl NodeChannel {
    /// Channel id from the RPC registry.
    #[must_use]
    pub const fn channel_id(&self) -> u32 {
        self.channel_id
    }

    /// Writes one raw framed message payload.
    pub fn write_message(&mut self, payload: &[u8]) -> Result<(), RpcError> {
        block_on(self.writer.write_message(payload))
    }

    // Writes one raw framed message payload with a caller-local deadline.
    // Deadline expiry drops the local wait only. The intended probe pattern is
    // to close the connection or shut down the short-lived probe rather than
    // reusing the channel after this error.
    fn write_message_with_timeout(
        &mut self,
        payload: &[u8],
        timeout: Duration,
    ) -> Result<(), NodeOpError> {
        block_on_deadline(self.writer.write_message(payload), timeout)
            .ok_or(NodeOpError::Deadline)?
            .map_err(NodeOpError::Rpc)
    }

    /// Postcard-encodes and writes one channel message.
    pub fn write_postcard<T: Serialize>(&mut self, value: &T) -> Result<(), RpcError> {
        block_on(self.writer.write_postcard(value))
    }

    /// Postcard-encodes and writes one channel message with a caller-local deadline.
    ///
    /// Encoding happens before the deadline-aware write wait: deterministic
    /// encode failures are returned immediately and are never hidden as an
    /// already-running wire operation.
    pub fn write_postcard_with_timeout<T: Serialize>(
        &mut self,
        value: &T,
        timeout: Duration,
    ) -> Result<(), NodeOpError> {
        let payload = lattice_rpc::encode_postcard(value).map_err(NodeOpError::Rpc)?;
        self.write_message_with_timeout(payload.as_ref(), timeout)
    }

    /// Reads the next raw framed message payload; `Ok(None)` is peer finish.
    pub fn read_message(&mut self) -> Result<Option<Bytes>, RpcError> {
        block_on(self.reader.read_message())
    }

    /// Reads the next raw framed message payload with a caller-local deadline.
    pub fn read_message_with_timeout(
        &mut self,
        timeout: Duration,
    ) -> Result<Option<Bytes>, NodeOpError> {
        block_on_deadline(self.reader.read_message(), timeout)
            .ok_or(NodeOpError::Deadline)?
            .map_err(NodeOpError::Rpc)
    }

    /// Reads and postcard-decodes the next channel message with a caller-local deadline.
    pub fn read_postcard_with_timeout<T: DeserializeOwned>(
        &mut self,
        timeout: Duration,
    ) -> Result<Option<T>, NodeOpError> {
        block_on_deadline(self.reader.read_postcard(), timeout)
            .ok_or(NodeOpError::Deadline)?
            .map_err(NodeOpError::Rpc)
    }

    /// Finishes this send direction at a frame boundary.
    pub fn finish(&mut self) -> Result<(), RpcError> {
        self.writer.finish()
    }

    /// Resets the channel stream immediately.
    pub fn reset(&mut self) -> Result<(), RpcError> {
        self.writer.reset()
    }
}
