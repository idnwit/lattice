//! Virtual peer addresses: what quinn sees instead of a real path (01-transport.md, Paths rules 8–9).

use crate::msg::MAX_PEERS;
use lattice_key::NodeId;
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

/// `240.0.0.0/4`: class E, never routed (RFC 1112).
const PREFIX: u32 = 0xF000_0000;
/// The port of every virtual address (rule 8).
const PORT: u16 = 1;

/// Two-way map `NodeId ↔ virtual address`. The n-th new peer gets `240.0.0.0 + n`, port 1.
/// Entries are never removed: a peer keeps its address for the life of the socket, so
/// quinn's view of a connection never changes.
#[derive(Debug, Default)]
pub(crate) struct VirtualAddrs {
    by_node: BTreeMap<NodeId, SocketAddr>,
    /// The peer of `240.0.0.0 + n` at index `n - 1`.
    nodes: Vec<NodeId>,
}

impl VirtualAddrs {
    /// The address of `node`, assigned on first use. `None` once [`MAX_PEERS`] peers have
    /// one (rule 9).
    pub(crate) fn addr_of(&mut self, node: NodeId) -> Option<SocketAddr> {
        if let Some(addr) = self.by_node.get(&node) {
            return Some(*addr);
        }
        if self.nodes.len() >= MAX_PEERS {
            return None;
        }
        self.nodes.push(node);
        let n = u32::try_from(self.nodes.len()).ok()?;
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::from(PREFIX | n)), PORT);
        self.by_node.insert(node, addr);
        Some(addr)
    }

    /// The peer behind a virtual address. Accepts the v4-mapped form an IPv6 socket uses.
    pub(crate) fn node_at(&self, addr: SocketAddr) -> Option<NodeId> {
        let IpAddr::V4(ip) = addr.ip().to_canonical() else {
            return None;
        };
        let n = u32::from(ip).checked_sub(PREFIX)?;
        let i = usize::try_from(n).ok()?.checked_sub(1)?;
        (addr.port() == PORT).then(|| self.nodes.get(i).copied())?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_key::{NodeKey, SecretKeyBytes};
    use std::net::Ipv6Addr;

    fn id(seed: u8) -> NodeId {
        NodeKey::from_secret(SecretKeyBytes::new([seed; 32])).node_id()
    }

    /// Paths rules 8–9: the n-th new peer gets `240.0.0.n`, port 1, for the life of the
    /// map; a known peer keeps its address.
    #[test]
    fn virtual_addresses_count_up_under_class_e() {
        let mut v = VirtualAddrs::default();
        let want = |n: u8| SocketAddr::from(([240, 0, 0, n], 1));
        assert_eq!(v.addr_of(id(7)), Some(want(1)));
        assert_eq!(v.addr_of(id(3)), Some(want(2)));
        assert_eq!(v.addr_of(id(7)), Some(want(1)), "stable");
        assert_eq!(v.addr_of(id(9)), Some(want(3)));
        for (n, node) in [(1, id(7)), (2, id(3)), (3, id(9))] {
            assert_eq!(v.node_at(want(n)), Some(node), "case={n}");
        }
        assert_eq!(v.node_at(want(4)), None, "not given yet");
        assert_eq!(
            v.node_at(SocketAddr::from(([240, 0, 0, 1], 2))),
            None,
            "port"
        );
        assert_eq!(
            v.node_at(SocketAddr::from(([241, 0, 0, 1], 1))),
            None,
            "net"
        );
    }

    #[test]
    fn a_v4_mapped_address_finds_the_same_peer() {
        let mut v = VirtualAddrs::default();
        let addr = v.addr_of(id(2)).unwrap();
        let SocketAddr::V4(a) = addr else { panic!() };
        let mapped = SocketAddr::new(IpAddr::V6(a.ip().to_ipv6_mapped()), a.port());
        assert_eq!(v.node_at(mapped), Some(id(2)));
        assert_eq!(
            v.node_at(SocketAddr::new(Ipv6Addr::LOCALHOST.into(), 1)),
            None
        );
    }

    fn many(n: u16) -> NodeId {
        let mut secret = [0u8; 32];
        secret[..2].copy_from_slice(&n.to_be_bytes());
        NodeKey::from_secret(SecretKeyBytes::new(secret)).node_id()
    }

    #[test]
    fn a_full_map_drops_new_peers_and_keeps_known_ones() {
        let mut v = VirtualAddrs::default();
        let mut n = 0u16;
        while v.nodes.len() < MAX_PEERS {
            v.addr_of(many(n));
            n += 1;
        }
        let known = v.addr_of(many(0));
        assert!(known.is_some());
        assert_eq!(v.addr_of(many(n)), None);
    }
}
