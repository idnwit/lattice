//! Primitive wire coding helpers shared by the frame codec in `super`.
//!
//! Length-prefixed byte strings, fixed-width integers and endpoint coding.
//! Everything here is `pub(super)`: crate-invisible plumbing, no API change.

use super::{IPV4, IPV6, RelayWireError};
use crate::types::RelayPeerId;
use bytes::Bytes;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};

pub(super) fn exact(rest: &[u8]) -> Result<(), RelayWireError> {
    if rest.is_empty() {
        Ok(())
    } else {
        Err(RelayWireError::Malformed)
    }
}

pub(super) fn decode_exact<const N: usize>(
    bytes: &[u8],
) -> Result<([u8; N], &[u8]), RelayWireError> {
    let (raw, rest) = bytes
        .split_first_chunk::<N>()
        .ok_or(RelayWireError::Malformed)?;
    Ok((*raw, rest))
}

pub(super) fn decode_u32(bytes: &[u8]) -> Result<(u32, &[u8]), RelayWireError> {
    let (raw, rest) = bytes
        .split_first_chunk::<4>()
        .ok_or(RelayWireError::Malformed)?;
    Ok((u32::from_be_bytes(*raw), rest))
}

pub(super) fn decode_len_bytes(bytes: &[u8]) -> Result<(&[u8], &[u8]), RelayWireError> {
    let (len, rest) = decode_u32(bytes)?;
    let len = usize::try_from(len).map_err(|_| RelayWireError::Malformed)?;
    if rest.len() < len {
        return Err(RelayWireError::Malformed);
    }
    Ok(rest.split_at(len))
}

pub(super) fn decode_final_bytes(bytes: &[u8]) -> Result<Bytes, RelayWireError> {
    let (payload, rest) = decode_len_bytes(bytes)?;
    exact(rest)?;
    Ok(Bytes::copy_from_slice(payload))
}

pub(super) fn decode_peer<P: RelayPeerId>(bytes: &[u8]) -> Result<(P, &[u8]), RelayWireError> {
    let (peer_bytes, rest) = decode_len_bytes(bytes)?;
    let peer = P::try_from(peer_bytes).map_err(|_| RelayWireError::InvalidPeer)?;
    Ok((peer, rest))
}

pub(super) fn push_len_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    let len = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(bytes);
}

pub(super) fn push_endpoint(out: &mut Vec<u8>, endpoint: SocketAddr) {
    match endpoint {
        SocketAddr::V4(addr) => {
            out.push(IPV4);
            out.extend_from_slice(&addr.ip().octets());
            out.extend_from_slice(&addr.port().to_be_bytes());
        }
        SocketAddr::V6(addr) => {
            out.push(IPV6);
            out.extend_from_slice(&addr.ip().octets());
            out.extend_from_slice(&addr.port().to_be_bytes());
            out.extend_from_slice(&addr.flowinfo().to_be_bytes());
            out.extend_from_slice(&addr.scope_id().to_be_bytes());
        }
    }
}

pub(super) fn decode_endpoint(bytes: &[u8]) -> Result<(SocketAddr, &[u8]), RelayWireError> {
    let Some((tag, rest)) = bytes.split_first() else {
        return Err(RelayWireError::Malformed);
    };
    match *tag {
        IPV4 => {
            if rest.len() < 6 {
                return Err(RelayWireError::Malformed);
            }
            let ip = Ipv4Addr::new(rest[0], rest[1], rest[2], rest[3]);
            let port = u16::from_be_bytes([rest[4], rest[5]]);
            Ok((SocketAddr::V4(SocketAddrV4::new(ip, port)), &rest[6..]))
        }
        IPV6 => {
            if rest.len() < 26 {
                return Err(RelayWireError::Malformed);
            }
            let mut ip = [0; 16];
            ip.copy_from_slice(&rest[..16]);
            let port = u16::from_be_bytes([rest[16], rest[17]]);
            let flowinfo = u32::from_be_bytes([rest[18], rest[19], rest[20], rest[21]]);
            let scope_id = u32::from_be_bytes([rest[22], rest[23], rest[24], rest[25]]);
            Ok((
                SocketAddr::V6(SocketAddrV6::new(
                    Ipv6Addr::from(ip),
                    port,
                    flowinfo,
                    scope_id,
                )),
                &rest[26..],
            ))
        }
        _ => Err(RelayWireError::Malformed),
    }
}
