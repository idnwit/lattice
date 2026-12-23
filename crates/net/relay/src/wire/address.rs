//! Address field (CX-71): one family byte, the IP bytes, a big-endian port.

use super::{RelayWireError, take as take_array};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

const FAMILY_V4: u8 = 4;
const FAMILY_V6: u8 = 6;

pub(super) fn put(out: &mut Vec<u8>, address: SocketAddr) {
    match address.ip() {
        IpAddr::V4(ip) => {
            out.push(FAMILY_V4);
            out.extend_from_slice(&ip.octets());
        }
        IpAddr::V6(ip) => {
            out.push(FAMILY_V6);
            out.extend_from_slice(&ip.octets());
        }
    }
    out.extend_from_slice(&address.port().to_be_bytes());
}

pub(super) fn take(bytes: &[u8]) -> Result<(SocketAddr, &[u8]), RelayWireError> {
    let (&family, rest) = bytes.split_first().ok_or(RelayWireError::Truncated)?;
    let (ip, rest) = match family {
        FAMILY_V4 => {
            let (octets, rest) = take_array::<4>(rest)?;
            (IpAddr::V4(Ipv4Addr::from(*octets)), rest)
        }
        FAMILY_V6 => {
            let (octets, rest) = take_array::<16>(rest)?;
            (IpAddr::V6(Ipv6Addr::from(*octets)), rest)
        }
        _ => return Err(RelayWireError::BadAddress),
    };
    let (port, rest) = take_array::<2>(rest)?;
    Ok((SocketAddr::new(ip, u16::from_be_bytes(*port)), rest))
}
