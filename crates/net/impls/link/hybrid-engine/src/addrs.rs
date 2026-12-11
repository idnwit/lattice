//! Binary addr-exchange codec carried inside `ControlRecord::AddrExchange`.
//!
//! The format is private to this engine version: one count byte, then that
//! many exact-shape chain entries. Parsing is exact — a wrong count, an
//! unknown tag, a truncated entry, or one trailing byte rejects the whole
//! record, so a malformed exchange never partially applies.

use lattice_link_contract::Chain;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Largest chain count in one addr-exchange record (CX control constants).
pub(crate) const MAX_ADDR_CHAINS: usize = 16;

const TAG_V4_DIRECT: u8 = 0;
const TAG_V4_RELAYED: u8 = 1;
const TAG_V6_DIRECT: u8 = 2;
const TAG_V6_RELAYED: u8 = 3;

/// Encodes at most `MAX_ADDR_CHAINS` chains into the binary exchange form.
pub(crate) fn encode_chains(chains: &[Chain]) -> Vec<u8> {
    let chains = &chains[..chains.len().min(MAX_ADDR_CHAINS)];
    let mut out = Vec::with_capacity(1 + chains.len() * 19);
    out.push(chains.len() as u8);
    for chain in chains {
        let v6 = chain.endpoint().is_ipv6();
        let tag = match (v6, chain.is_relayed()) {
            (false, false) => TAG_V4_DIRECT,
            (false, true) => TAG_V4_RELAYED,
            (true, false) => TAG_V6_DIRECT,
            (true, true) => TAG_V6_RELAYED,
        };
        out.push(tag);
        match chain.endpoint().ip() {
            IpAddr::V4(ip) => out.extend_from_slice(&ip.octets()),
            IpAddr::V6(ip) => out.extend_from_slice(&ip.octets()),
        }
        out.extend_from_slice(&chain.endpoint().port().to_be_bytes());
    }
    out
}

/// Parses one exact chain entry, returning the chain and the remaining bytes.
fn decode_entry(bytes: &[u8]) -> Option<(Chain, &[u8])> {
    let (&tag, tail) = bytes.split_first()?;
    if tag > TAG_V6_RELAYED {
        return None;
    }
    let v6 = matches!(tag, TAG_V6_DIRECT | TAG_V6_RELAYED);
    let relayed = matches!(tag, TAG_V4_RELAYED | TAG_V6_RELAYED);
    let width = if v6 { 16 } else { 4 };
    if tail.len() < width + 2 {
        return None;
    }
    let (ip_bytes, tail) = tail.split_at(width);
    let (port_bytes, rest) = tail.split_at(2);
    let ip = if v6 {
        IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(ip_bytes).ok()?))
    } else {
        IpAddr::V4(Ipv4Addr::from(<[u8; 4]>::try_from(ip_bytes).ok()?))
    };
    let port = u16::from_be_bytes([port_bytes[0], port_bytes[1]]);
    let endpoint = std::net::SocketAddr::new(ip, port);
    let chain = if relayed {
        Chain::relayed(endpoint)
    } else {
        Chain::direct(endpoint)
    };
    Some((chain, rest))
}

/// Decodes one exact binary exchange record. Any deviation — count beyond
/// `MAX_ADDR_CHAINS`, unknown tag, truncated entry, trailing bytes — rejects
/// the entire record.
pub(crate) fn decode_chains(bytes: &[u8]) -> Option<Vec<Chain>> {
    let (&count, mut rest) = bytes.split_first()?;
    let count = usize::from(count);
    if count > MAX_ADDR_CHAINS {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let (chain, tail) = decode_entry(rest)?;
        out.push(chain);
        rest = tail;
    }
    // Exact parsing: trailing bytes reject the record.
    if rest.is_empty() { Some(out) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::SocketAddr;

    fn addr4(port: u16) -> SocketAddr {
        format!("192.0.2.1:{port}").parse().expect("addr")
    }

    fn addr6(port: u16) -> SocketAddr {
        format!("[2001:db8::1]:{port}").parse().expect("addr")
    }

    #[test]
    fn roundtrip_all_four_forms() {
        let chains = [
            Chain::direct(addr4(1)),
            Chain::relayed(addr4(2)),
            Chain::direct(addr6(3)),
            Chain::relayed(addr6(4)),
        ];
        assert_eq!(
            decode_chains(&encode_chains(&chains)),
            Some(chains.to_vec()),
            "case=roundtrip"
        );
        assert_eq!(
            decode_chains(&encode_chains(&[])),
            Some(Vec::new()),
            "case=empty"
        );
    }

    #[test]
    fn malformed_and_trailing_bytes_are_rejected() {
        let good = encode_chains(&[Chain::direct(addr4(1))]);
        assert_eq!(
            decode_chains(&good[..good.len() - 1]),
            None,
            "case=truncated"
        );
        let mut trailing = good.clone();
        trailing.push(0);
        assert_eq!(decode_chains(&trailing), None, "case=trailing");
        let mut bad_tag = good.clone();
        bad_tag[1] = 9;
        assert_eq!(decode_chains(&bad_tag), None, "case=unknown_tag");
        assert_eq!(decode_chains(&[]), None, "case=empty_input");
        assert_eq!(decode_chains(&[1]), None, "case=missing_entries");
        assert_eq!(decode_chains(&[2]), None, "case=count_overrun");
        let over = (MAX_ADDR_CHAINS + 1) as u8;
        assert_eq!(decode_chains(&[over]), None, "case=count_bound");
    }

    #[test]
    fn encode_bounds_the_count() {
        let chains: Vec<Chain> = (0..40u16)
            .map(|port| Chain::direct(addr4(port + 1)))
            .collect();
        let encoded = encode_chains(&chains);
        assert_eq!(encoded[0] as usize, MAX_ADDR_CHAINS, "case=capped");
        assert_eq!(
            decode_chains(&encoded).map(|c| c.len()),
            Some(MAX_ADDR_CHAINS),
            "case=decodes_capped"
        );
    }

    #[test]
    fn relay_marker_is_part_of_the_encoding() {
        let direct = encode_chains(&[Chain::direct(addr4(7))]);
        let relayed = encode_chains(&[Chain::relayed(addr4(7))]);
        assert_ne!(direct, relayed, "case=marker_distinct");
    }
}
