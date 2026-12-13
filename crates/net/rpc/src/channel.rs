use crate::codec::{decode_postcard, encode_postcard};
use crate::error::RpcError;
use crate::wire::{FrameReader, write_frame};
use bytes::Bytes;
use lattice_reliable_contract::{ReliableRecvStream, ReliableSendStream};
use serde::{Serialize, de::DeserializeOwned};

/// One registered channel instance on one reliable stream.
///
/// Frames carry only the owner spec's postcard payloads. Split the channel to
/// give the read and write halves to independent tasks or futures.
pub struct Channel<S, R> {
    channel_id: u32,
    send: S,
    recv: R,
}

impl<S, R> Channel<S, R> {
    pub(crate) fn new(channel_id: u32, send: S, recv: R) -> Self {
        Self {
            channel_id,
            send,
            recv,
        }
    }

    /// Channel id from the RPC registry.
    #[must_use]
    pub const fn channel_id(&self) -> u32 {
        self.channel_id
    }

    /// Splits the channel into independently owned write and read halves.
    #[must_use]
    pub fn split(self) -> (ChannelWriter<S>, ChannelReader<R>)
    where
        S: ReliableSendStream,
        R: ReliableRecvStream,
    {
        (ChannelWriter::new(self.send), ChannelReader::new(self.recv))
    }

    /// Returns the raw reliable stream halves.
    ///
    /// Escape hatch: bytes written through the raw halves bypass RPC framing
    /// guarantees; the peer will reset the stream as malformed.
    #[must_use]
    pub fn into_parts(self) -> (S, R) {
        (self.send, self.recv)
    }
}

/// Owned write half of one channel instance.
pub struct ChannelWriter<S> {
    send: S,
    state: HalfState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HalfState {
    Open,
    Finished,
    Reset,
}

impl<S: ReliableSendStream> ChannelWriter<S> {
    pub(crate) fn new(send: S) -> Self {
        Self {
            send,
            state: HalfState::Open,
        }
    }

    /// Writes one raw frame payload.
    pub async fn write_message(&mut self, payload: &[u8]) -> Result<(), RpcError> {
        self.require_open("write channel message")?;
        write_frame(&mut self.send, payload).await
    }

    /// Postcard-encodes and writes one owner-spec message.
    pub async fn write_postcard<T: Serialize>(&mut self, value: &T) -> Result<(), RpcError> {
        let payload = encode_postcard(value)?;
        self.write_message(payload.as_ref()).await
    }

    /// Finishes this send direction at a frame boundary.
    pub fn finish(&mut self) -> Result<(), RpcError> {
        self.require_open("finish channel")?;
        self.send.finish()?;
        self.state = HalfState::Finished;
        Ok(())
    }

    /// Resets the stream immediately, cancelling the channel.
    pub fn reset(&mut self) -> Result<(), RpcError> {
        self.require_open("reset channel")?;
        self.send.reset()?;
        self.state = HalfState::Reset;
        Ok(())
    }

    fn require_open(&self, operation: &'static str) -> Result<(), RpcError> {
        if self.state == HalfState::Open {
            Ok(())
        } else {
            Err(RpcError::InvalidState { operation })
        }
    }
}

/// Owned read half of one channel instance.
pub struct ChannelReader<R> {
    recv: R,
    /// The frame a dropped `read_message` left half read (RPC-36).
    frame: FrameReader,
}

impl<R: ReliableRecvStream> ChannelReader<R> {
    pub(crate) fn new(recv: R) -> Self {
        Self {
            recv,
            frame: FrameReader::default(),
        }
    }

    /// Reads the next raw frame payload; `Ok(None)` is peer finish.
    ///
    /// The payload length is capped before allocation. Finish in the middle of
    /// a frame is a protocol failure. Cancel-safe when the stream's own reads
    /// are: a dropped call loses no bytes and the next call resumes the frame
    /// (RPC-36).
    pub async fn read_message(&mut self) -> Result<Option<Bytes>, RpcError> {
        self.frame.read(&mut self.recv).await
    }

    /// Reads and postcard-decodes the next owner-spec message.
    pub async fn read_postcard<T: DeserializeOwned>(&mut self) -> Result<Option<T>, RpcError> {
        let Some(frame) = self.read_message().await? else {
            return Ok(None);
        };
        decode_postcard(frame.as_ref()).map(Some)
    }

    /// Returns the raw reliable receive half.
    ///
    /// Escape hatch: bytes read through the raw half bypass RPC framing
    /// guarantees; frame boundaries are no longer enforced.
    #[must_use]
    pub fn into_inner(self) -> R {
        self.recv
    }
}
