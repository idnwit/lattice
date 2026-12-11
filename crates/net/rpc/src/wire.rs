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
    let Some(len) = read_len(recv).await? else {
        return Ok(None);
    };
    if len > MAX_FRAME_LEN {
        return Err(RpcError::FrameOversize { len });
    }
    if len == 0 {
        return Ok(Some(Bytes::new()));
    }
    // `len` is capped before this allocation.
    let mut payload = vec![0_u8; len];
    read_exact_or_truncated(recv, &mut payload).await?;
    Ok(Some(Bytes::from(payload)))
}

async fn read_len<R: ReliableRecvStream>(recv: &mut R) -> Result<Option<usize>, RpcError> {
    let mut prefix = [0_u8; FRAME_LEN_BYTES];
    let mut filled = 0;
    while filled < FRAME_LEN_BYTES {
        let read = recv.read(&mut prefix[filled..]).await?;
        match read {
            None if filled == 0 => return Ok(None),
            None => return Err(RpcError::FrameTruncated),
            Some(0) => return Err(RpcError::ZeroLengthRead),
            Some(n) => filled += n,
        }
    }
    Ok(Some(u32::from_be_bytes(prefix) as usize))
}

async fn read_exact_or_truncated<R: ReliableRecvStream>(
    recv: &mut R,
    buf: &mut [u8],
) -> Result<(), RpcError> {
    let mut filled = 0;
    while filled < buf.len() {
        let read = recv.read(&mut buf[filled..]).await?;
        match read {
            None => return Err(RpcError::FrameTruncated),
            Some(0) => return Err(RpcError::ZeroLengthRead),
            Some(n) => filled += n,
        }
    }
    Ok(())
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
