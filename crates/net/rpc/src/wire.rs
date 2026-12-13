use crate::codec::{FRAME_LEN_BYTES, MAX_FRAME_LEN, encode_frame};
use crate::error::RpcError;
use bytes::Bytes;
use lattice_reliable_contract::{ReliableRecvStream, ReliableSendStream};

pub(crate) async fn write_frame<S: ReliableSendStream>(
    send: &mut S,
    payload: &[u8],
) -> Result<(), RpcError> {
    let frame = encode_frame(payload)?;
    send.write_all(frame.as_ref()).await?;
    Ok(())
}

pub(crate) async fn read_frame<R: ReliableRecvStream>(
    recv: &mut R,
) -> Result<Option<Bytes>, RpcError> {
    FrameReader::default().read(recv).await
}

/// The frame being read, kept across dropped reads (RPC-36).
///
/// Every byte a completed stream read returned lands here, so a read future
/// dropped between stream reads loses nothing; the next call resumes.
#[derive(Debug, Default)]
pub(crate) struct FrameReader {
    prefix: [u8; FRAME_LEN_BYTES],
    prefix_filled: usize,
    /// Allocated once the prefix is complete and its length is capped.
    payload: Option<Vec<u8>>,
    payload_filled: usize,
    /// A read failed, so the stream is out of frame sync for good (RPC-37).
    failed: bool,
}

impl FrameReader {
    /// Reads the rest of the current frame; `Ok(None)` is finish at a frame
    /// boundary. After an error every later read fails.
    pub(crate) async fn read<R: ReliableRecvStream>(
        &mut self,
        recv: &mut R,
    ) -> Result<Option<Bytes>, RpcError> {
        if self.failed {
            return Err(RpcError::InvalidState {
                operation: "read after a failed frame read",
            });
        }
        let result = self.read_frame(recv).await;
        self.failed = result.is_err();
        result
    }

    async fn read_frame<R: ReliableRecvStream>(
        &mut self,
        recv: &mut R,
    ) -> Result<Option<Bytes>, RpcError> {
        while self.payload.is_none() {
            let read = recv.read(&mut self.prefix[self.prefix_filled..]).await?;
            match read {
                None if self.prefix_filled == 0 => return Ok(None),
                None => return Err(RpcError::FrameTruncated),
                Some(0) => return Err(RpcError::ZeroLengthRead),
                Some(n) => self.prefix_filled += n,
            }
            if self.prefix_filled == FRAME_LEN_BYTES {
                let len = u32::from_be_bytes(self.prefix) as usize;
                if len > MAX_FRAME_LEN {
                    return Err(RpcError::FrameOversize { len });
                }
                // `len` is capped before this allocation.
                self.payload = Some(vec![0_u8; len]);
            }
        }
        while let Some(payload) = self.payload.as_mut()
            && self.payload_filled < payload.len()
        {
            let read = recv.read(&mut payload[self.payload_filled..]).await?;
            match read {
                None => return Err(RpcError::FrameTruncated),
                Some(0) => return Err(RpcError::ZeroLengthRead),
                Some(n) => self.payload_filled += n,
            }
        }
        let payload = self.payload.take().unwrap_or_default();
        *self = Self::default();
        Ok(Some(Bytes::from(payload)))
    }
}

/// Best-effort stream reset after a protocol or transport failure.
///
/// The original error remains authoritative for the caller, so a reset
/// failure is deliberately ignored.
pub(crate) fn reset_best_effort<S: ReliableSendStream>(send: &mut S) {
    match send.reset() {
        Ok(()) | Err(_) => {}
    }
}

pub(crate) async fn read_one_frame_then_fin<R: ReliableRecvStream>(
    recv: &mut R,
    missing: RpcError,
    context: &'static str,
) -> Result<Bytes, RpcError> {
    let Some(frame) = read_frame(recv).await? else {
        return Err(missing);
    };
    if read_frame(recv).await?.is_some() {
        return Err(RpcError::ExtraFrame { context });
    }
    Ok(frame)
}
