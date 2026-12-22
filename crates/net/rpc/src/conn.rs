use crate::call::{Incoming, IncomingCall, OutgoingCall, StreamedResponse};
use crate::channel::Channel;
use crate::codec::{
    INTENT_CHANNEL_ID, SYNC_CHANNEL_ID, StreamHeader, TEST_CHANNEL_ID, decode_header, encode_header,
};
use crate::error::RpcError;
use crate::wire::{read_frame, reset_best_effort, write_frame};
use bytes::Bytes;
use lattice_link_contract::NodeId;
use lattice_reliable_contract::{
    CloseReason, ReliableConn, ReliableRecvStream, ReliableSendStream, ReliableTransport,
};
use serde::{Serialize, de::DeserializeOwned};

/// Thin RPC adapter over a reliable transport.
///
/// It owns no tasks and no shared mutable state. The caller chooses the
/// executor and decides how accepted streams are scheduled.
pub struct RpcPeer<T> {
    transport: T,
}

impl<T: ReliableTransport> RpcPeer<T> {
    /// Wraps a reliable transport.
    #[must_use]
    pub const fn new(transport: T) -> Self {
        Self { transport }
    }

    /// Borrows the wrapped transport.
    ///
    /// Escape hatch: streams opened through the transport directly bypass RPC
    /// framing guarantees; the peer will reset them as malformed.
    #[must_use]
    pub const fn transport(&self) -> &T {
        &self.transport
    }

    /// Connects to `peer` and wraps the reliable connection in RPC semantics.
    pub async fn connect(&self, peer: NodeId) -> Result<RpcConn<T::Conn>, RpcError> {
        self.transport
            .connect(peer)
            .await
            .map(RpcConn::new)
            .map_err(Into::into)
    }

    /// Accepts the next inbound reliable connection.
    pub async fn accept(&self) -> Result<(NodeId, RpcConn<T::Conn>), RpcError> {
        let (peer, conn) = self.transport.accept().await?;
        Ok((peer, RpcConn::new(conn)))
    }

    /// Gracefully closes all transport connections.
    pub async fn shutdown(&self) {
        self.transport.shutdown().await;
    }
}

/// An accepted stream whose header is still unread.
pub struct PendingStream<S, R> {
    send: S,
    recv: R,
}

impl<S, R> PendingStream<S, R>
where
    S: ReliableSendStream,
    R: ReliableRecvStream,
{
    /// Reads the stream header. A bad header resets the stream.
    pub async fn read_header(self) -> Result<Incoming<S, R>, RpcError> {
        let Self { mut send, mut recv } = self;
        let header = match read_frame(&mut recv).await {
            Ok(Some(frame)) => decode_header(frame.as_ref()),
            Ok(None) => Err(RpcError::MalformedHeader),
            Err(error) => Err(error),
        };
        match header {
            Ok(StreamHeader::Call { method }) => {
                Ok(Incoming::Call(IncomingCall { method, send, recv }))
            }
            Ok(StreamHeader::Channel { channel_id }) if channel_available(channel_id) => {
                Ok(Incoming::Channel(Channel::new(channel_id, send, recv)))
            }
            Ok(StreamHeader::Channel { channel_id }) => {
                reset_best_effort(&mut send);
                Err(RpcError::UnknownChannel(channel_id))
            }
            Err(error) => {
                reset_best_effort(&mut send);
                Err(error)
            }
        }
    }
}

/// Thin RPC adapter over one reliable peer connection.
pub struct RpcConn<C> {
    conn: C,
}

impl<C: ReliableConn> RpcConn<C> {
    /// Wraps one reliable connection.
    #[must_use]
    pub const fn new(conn: C) -> Self {
        Self { conn }
    }

    /// Borrows the wrapped reliable connection.
    ///
    /// Escape hatch: streams opened through the connection directly bypass RPC
    /// framing guarantees; the peer will reset them as malformed.
    #[must_use]
    pub const fn conn(&self) -> &C {
        &self.conn
    }

    /// Verified peer identity from the reliable connection.
    #[must_use]
    pub fn remote_id(&self) -> NodeId {
        self.conn.remote_id()
    }

    /// Opens a call stream and writes its call header.
    ///
    /// Use the high-level `start_unary_call` or `streamed_call` unless the
    /// caller needs an explicit cancellation point before request finish.
    pub async fn open_call(
        &self,
        method: &str,
    ) -> Result<OutgoingCall<C::Send, C::Recv>, RpcError> {
        let header = StreamHeader::Call {
            method: method.to_owned(),
        };
        let (send, recv) = open_with_header(&self.conn, &header).await?;
        Ok(OutgoingCall::new(send, recv))
    }

    /// Opens a call, writes the typed request, and finishes the request side.
    pub async fn start_unary_call<Req: Serialize>(
        &self,
        method: &str,
        request: &Req,
    ) -> Result<OutgoingCall<C::Send, C::Recv>, RpcError> {
        self.start_call(method, request).await
    }

    /// Performs a complete one-shot typed call.
    ///
    /// Dropping this future before completion is not explicit cancellation:
    /// stream teardown then depends on the reliable implementation's `Drop`.
    /// Use `open_call` plus `OutgoingCall::cancel` when cancellation must be a
    /// reset observable by the peer. Timeouts are caller policy (RPC-6).
    pub async fn unary_call<Req, Resp>(&self, method: &str, request: &Req) -> Result<Resp, RpcError>
    where
        Req: Serialize,
        Resp: DeserializeOwned,
    {
        let mut call = self.start_unary_call(method, request).await?;
        call.response().await
    }

    /// Performs a complete one-shot call whose frames carry raw bytes.
    ///
    /// The request frame payload is `request` exactly and the response frame
    /// payload is returned exactly. Methods whose contract defines opaque
    /// payload bytes, such as app intents, use this instead of postcard
    /// encoding a wrapper value. Cancellation and timeouts are as for
    /// [`Self::unary_call`].
    pub async fn unary_call_bytes(&self, method: &str, request: &[u8]) -> Result<Bytes, RpcError> {
        let mut call = self.open_call(method).await?;
        if let Err(error) = call.write_request_bytes(request).await {
            cancel_best_effort(&mut call);
            return Err(error);
        }
        if let Err(error) = call.finish_request() {
            cancel_best_effort(&mut call);
            return Err(error);
        }
        call.response_bytes().await
    }

    /// Opens a streamed-response call and reads its typed metadata frame.
    ///
    /// Raw payload bytes after the metadata frame are exposed on the returned
    /// value. Partial payload delivery is possible; recovery is restarting the
    /// call (RPC-29).
    pub async fn streamed_call<Req, Meta>(
        &self,
        method: &str,
        request: &Req,
    ) -> Result<StreamedResponse<C::Recv, Meta>, RpcError>
    where
        Req: Serialize,
        Meta: DeserializeOwned,
    {
        let call = self.start_call(method, request).await?;
        call.metadata().await
    }

    /// Opens one instance of a registered channel.
    ///
    /// The test channel is available only when this crate is built with its
    /// explicit `testkit` feature. Two simultaneous opens of one id remain
    /// independent streams (RPC-24).
    pub async fn open_channel(
        &self,
        channel_id: u32,
    ) -> Result<Channel<C::Send, C::Recv>, RpcError> {
        if !channel_available(channel_id) {
            return Err(RpcError::UnknownChannel(channel_id));
        }
        let header = StreamHeader::Channel { channel_id };
        let (send, recv) = open_with_header(&self.conn, &header).await?;
        Ok(Channel::new(channel_id, send, recv))
    }

    /// Accepts the next inbound stream and reads its stream header.
    ///
    /// Malformed headers and unknown or unavailable channel ids reset the
    /// stream before this method returns an error. A serving loop that must
    /// outlive a bad stream uses [`Self::accept_stream`] instead.
    pub async fn accept(&self) -> Result<Incoming<C::Send, C::Recv>, RpcError> {
        self.accept_stream().await?.read_header().await
    }

    /// Accepts the next inbound stream without reading it.
    ///
    /// An error here is a failure of the connection; an error of
    /// [`PendingStream::read_header`] concerns that stream only (RPC-38).
    pub async fn accept_stream(&self) -> Result<PendingStream<C::Send, C::Recv>, RpcError> {
        let (send, recv) = self.conn.accept_bi().await?;
        Ok(PendingStream { send, recv })
    }

    /// Closes the underlying reliable connection.
    pub fn close(&self, reason: CloseReason) {
        self.conn.close(reason);
    }

    async fn start_call<Req: Serialize>(
        &self,
        method: &str,
        request: &Req,
    ) -> Result<OutgoingCall<C::Send, C::Recv>, RpcError> {
        let mut call = self.open_call(method).await?;
        if let Err(error) = call.write_request(request).await {
            cancel_best_effort(&mut call);
            return Err(error);
        }
        if let Err(error) = call.finish_request() {
            cancel_best_effort(&mut call);
            return Err(error);
        }
        Ok(call)
    }
}

fn channel_available(channel_id: u32) -> bool {
    matches!(channel_id, SYNC_CHANNEL_ID | INTENT_CHANNEL_ID)
        || (channel_id == TEST_CHANNEL_ID && cfg!(feature = "testkit"))
}

async fn open_with_header<C: ReliableConn>(
    conn: &C,
    header: &StreamHeader,
) -> Result<(C::Send, C::Recv), RpcError> {
    let payload = encode_header(header)?;
    let (mut send, recv) = conn.open_bi().await?;
    if let Err(error) = write_frame(&mut send, payload.as_ref()).await {
        reset_best_effort(&mut send);
        return Err(error);
    }
    Ok((send, recv))
}

fn cancel_best_effort<S, R>(call: &mut OutgoingCall<S, R>)
where
    S: ReliableSendStream,
    R: ReliableRecvStream,
{
    match call.cancel() {
        // Cancellation after an I/O failure is best-effort; preserve the
        // original error rather than replacing it.
        Ok(()) | Err(_) => {}
    }
}
