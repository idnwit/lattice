use crate::channel::Channel;
use crate::codec::{decode_postcard, encode_postcard};
use crate::error::RpcError;
use crate::wire::{read_frame, read_one_frame_then_fin, reset_best_effort, write_frame};
use bytes::Bytes;
use lattice_reliable_contract::{ReliableRecvStream, ReliableSendStream};
use serde::{Serialize, de::DeserializeOwned};

/// A header-valid inbound stream.
pub enum Incoming<S, R> {
    /// A call whose method still needs method-owner dispatch.
    Call(IncomingCall<S, R>),
    /// One registered channel instance.
    Channel(Channel<S, R>),
}

/// An inbound call stream after its valid call header.
pub struct IncomingCall<S, R> {
    pub(crate) method: String,
    pub(crate) send: S,
    pub(crate) recv: R,
}

impl<S, R> IncomingCall<S, R> {
    /// Method named by the call header.
    #[must_use]
    pub fn method(&self) -> &str {
        &self.method
    }
}

impl<S: ReliableSendStream, R> IncomingCall<S, R> {
    /// Resets the inbound call stream when the receiver cannot serve it.
    ///
    /// This consumes the call and is intended for accept-side scheduling or
    /// resource failures, never for method-level errors that have a typed response.
    pub fn reset(mut self) -> Result<(), RpcError> {
        self.send.reset().map_err(Into::into)
    }
}

/// Outbound call state with owned stream halves.
pub struct OutgoingCall<S, R> {
    send: S,
    recv: R,
    state: CallState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CallState {
    Open,
    RequestFinished,
    Cancelled,
}

impl<S: ReliableSendStream, R: ReliableRecvStream> OutgoingCall<S, R> {
    pub(crate) fn new(send: S, recv: R) -> Self {
        Self {
            send,
            recv,
            state: CallState::Open,
        }
    }

    /// Writes the typed request frame without finishing the send direction.
    pub async fn write_request<Req: Serialize>(&mut self, request: &Req) -> Result<(), RpcError> {
        self.require_state(CallState::Open, "write request")?;
        let payload = encode_postcard(request)?;
        write_frame(&mut self.send, payload.as_ref()).await
    }

    /// Writes `request` as the exact request frame payload, without postcard
    /// encoding and without finishing the send direction.
    pub async fn write_request_bytes(&mut self, request: &[u8]) -> Result<(), RpcError> {
        self.require_state(CallState::Open, "write request")?;
        write_frame(&mut self.send, request).await
    }

    /// Finishes the caller send direction at the request frame boundary.
    pub fn finish_request(&mut self) -> Result<(), RpcError> {
        self.require_state(CallState::Open, "finish request")?;
        self.send.finish()?;
        self.state = CallState::RequestFinished;
        Ok(())
    }

    /// Reads the exactly-one-frame unary response and requires peer finish.
    pub async fn response<Resp: DeserializeOwned>(&mut self) -> Result<Resp, RpcError> {
        self.require_state(CallState::RequestFinished, "read response")?;
        let frame =
            read_one_frame_then_fin(&mut self.recv, RpcError::MissingResponse, "unary response")
                .await?;
        decode_postcard(frame.as_ref())
    }

    /// Reads the exactly-one-frame unary response as raw bytes and requires
    /// peer finish.
    pub async fn response_bytes(&mut self) -> Result<Bytes, RpcError> {
        self.require_state(CallState::RequestFinished, "read response")?;
        read_one_frame_then_fin(&mut self.recv, RpcError::MissingResponse, "unary response").await
    }

    /// Reads the streamed-response metadata frame and returns the raw payload reader.
    pub async fn metadata<Meta: DeserializeOwned>(
        mut self,
    ) -> Result<StreamedResponse<R, Meta>, RpcError> {
        self.require_state(CallState::RequestFinished, "read stream metadata")?;
        let Some(frame) = read_frame(&mut self.recv).await? else {
            return Err(RpcError::MissingResponse);
        };
        let meta = decode_postcard(frame.as_ref())?;
        Ok(StreamedResponse::new(meta, self.recv))
    }

    /// Explicitly cancels the stream by resetting its write side.
    ///
    /// This is the cancellation primitive. Dropping a pending write/read
    /// future only drops local state; whether that closes the wire stream is
    /// reliable-implementation specific.
    pub fn cancel(&mut self) -> Result<(), RpcError> {
        if self.state == CallState::Cancelled {
            return Err(RpcError::InvalidState {
                operation: "cancel call",
            });
        }
        self.send.reset()?;
        self.state = CallState::Cancelled;
        Ok(())
    }

    fn require_state(&self, want: CallState, operation: &'static str) -> Result<(), RpcError> {
        if self.state == want {
            Ok(())
        } else {
            Err(RpcError::InvalidState { operation })
        }
    }
}

/// Raw payload reader returned by a streamed-response call.
pub struct StreamedResponse<R, Meta> {
    meta: Meta,
    recv: R,
}

impl<R, Meta> StreamedResponse<R, Meta> {
    fn new(meta: Meta, recv: R) -> Self {
        Self { meta, recv }
    }

    /// Metadata decoded from the first response frame.
    #[must_use]
    pub const fn metadata(&self) -> &Meta {
        &self.meta
    }

    /// Consumes the value and returns metadata plus the raw receive half.
    ///
    /// Escape hatch: bytes read through the raw half bypass RPC framing
    /// guarantees; payload boundaries are the caller's responsibility.
    #[must_use]
    pub fn into_parts(self) -> (Meta, R) {
        (self.meta, self.recv)
    }
}

impl<R: ReliableRecvStream, Meta> StreamedResponse<R, Meta> {
    /// Reads raw response payload bytes; `Ok(None)` means the callee finished.
    ///
    /// Pass a non-empty buffer. Payload bytes are not framed at this layer.
    pub async fn read_payload(&mut self, buf: &mut [u8]) -> Result<Option<usize>, RpcError> {
        if buf.is_empty() {
            return Ok(Some(0));
        }
        self.recv.read(buf).await.map_err(Into::into)
    }
}

/// Writer lent to one streamed-response method handler.
///
/// The handler writes exactly one metadata frame, then raw payload bytes, then
/// finish. The dispatcher keeps ownership so it can reset the stream when the
/// handler fails or returns without finishing.
pub struct StreamedResponseWriter<S: ReliableSendStream> {
    send: S,
    state: WriterState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WriterState {
    Open,
    Finished,
    Reset,
}

impl<S: ReliableSendStream> StreamedResponseWriter<S> {
    pub(crate) fn new(send: S) -> Self {
        Self {
            send,
            state: WriterState::Open,
        }
    }

    /// Writes the method-owned typed metadata frame.
    pub async fn write_metadata<T: Serialize>(&mut self, metadata: &T) -> Result<(), RpcError> {
        self.require_open("write stream metadata")?;
        let payload = encode_postcard(metadata)?;
        write_frame(&mut self.send, payload.as_ref()).await
    }

    /// Writes raw payload bytes. Empty writes are ignored.
    pub async fn write_payload(&mut self, bytes: &[u8]) -> Result<(), RpcError> {
        self.require_open("write stream payload")?;
        if !bytes.is_empty() {
            self.send.write_all(bytes).await?;
        }
        Ok(())
    }

    /// Finishes the callee send direction.
    pub fn finish(&mut self) -> Result<(), RpcError> {
        self.require_open("finish streamed response")?;
        self.send.finish()?;
        self.state = WriterState::Finished;
        Ok(())
    }

    /// Resets the stream explicitly.
    pub fn reset(&mut self) -> Result<(), RpcError> {
        self.require_open("reset streamed response")?;
        self.send.reset()?;
        self.state = WriterState::Reset;
        Ok(())
    }

    /// Resets best-effort after a handler failure, keeping the original
    /// error authoritative. A no-longer-open writer is left untouched, exactly
    /// like an explicit `reset` in that state.
    pub(crate) fn reset_best_effort(&mut self) {
        if self.state == WriterState::Open {
            reset_best_effort(&mut self.send);
            self.state = WriterState::Reset;
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.state == WriterState::Open
    }

    fn require_open(&self, operation: &'static str) -> Result<(), RpcError> {
        if self.state == WriterState::Open {
            Ok(())
        } else {
            Err(RpcError::InvalidState { operation })
        }
    }
}
