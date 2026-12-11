use crate::types::{NodeId, NodeIdHexError};
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::str::FromStr;

/// One chain element path: a UDP endpoint, optionally terminating in a relay.
///
/// Canonical text forms (v1, CX-1/CX-2):
///
/// - `/ip4/<ip>/udp/<port>` — direct IPv4 chain
/// - `/ip6/<ip>/udp/<port>` — direct IPv6 chain
/// - either form with terminal `/relay` — relayed chain
///
/// No dns, no tcp, and no other transports exist in v1. Equality is by
/// endpoint elements: IP, port, and the relay marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Chain {
    endpoint: SocketAddr,
    relayed: bool,
}

impl Chain {
    /// A direct chain to one UDP endpoint.
    #[must_use]
    pub const fn direct(endpoint: SocketAddr) -> Self {
        Self {
            endpoint,
            relayed: false,
        }
    }

    /// A chain that traverses the relay at one UDP endpoint.
    #[must_use]
    pub const fn relayed(endpoint: SocketAddr) -> Self {
        Self {
            endpoint,
            relayed: true,
        }
    }

    /// The UDP endpoint element of the chain.
    ///
    /// For a direct chain this is the peer's own endpoint; for a relayed
    /// chain it is the relay's endpoint (CX-1).
    #[must_use]
    pub const fn endpoint(&self) -> SocketAddr {
        self.endpoint
    }

    /// Whether the chain traverses a relay.
    #[must_use]
    pub const fn is_relayed(&self) -> bool {
        self.relayed
    }

    /// Canonical text form, e.g. `/ip4/192.0.2.1/udp/9000/relay`.
    ///
    /// IPv6 addresses render in the standard compressed lowercase form.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        match self.endpoint.ip() {
            IpAddr::V4(ip) => {
                out.push_str("/ip4/");
                out.push_str(&ip.to_string());
            }
            IpAddr::V6(ip) => {
                out.push_str("/ip6/");
                out.push_str(&ip.to_string());
            }
        }
        out.push_str("/udp/");
        out.push_str(&self.endpoint.port().to_string());
        if self.relayed {
            out.push_str("/relay");
        }
        out
    }

    /// Parses a chain in one of the v1 canonical forms.
    pub fn parse(text: &str) -> Result<Self, ChainParseError> {
        let segments: Vec<&str> = text.split('/').collect();
        let [empty, transport, ip, udp, port, rest @ ..] = segments.as_slice() else {
            return Err(ChainParseError::Shape);
        };
        if !empty.is_empty() {
            return Err(ChainParseError::Shape);
        }
        if *udp != "udp" {
            return Err(ChainParseError::MissingUdp);
        }
        let port_value: u16 = port.parse().map_err(|_| ChainParseError::BadPort)?;
        let relayed = match rest {
            [] => false,
            ["relay"] => true,
            _ => return Err(ChainParseError::TrailingElements),
        };
        let addr: IpAddr = match *transport {
            "ip4" => {
                let v4: Ipv4Addr = ip.parse().map_err(|_| ChainParseError::BadIp)?;
                IpAddr::V4(v4)
            }
            "ip6" => {
                let v6: Ipv6Addr = ip.parse().map_err(|_| ChainParseError::BadIp)?;
                IpAddr::V6(v6)
            }
            _ => return Err(ChainParseError::UnknownTransport),
        };
        Ok(Self {
            endpoint: SocketAddr::new(addr, port_value),
            relayed,
        })
    }
}

impl fmt::Display for Chain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_text())
    }
}

impl FromStr for Chain {
    type Err = ChainParseError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

/// Chain text decoding failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ChainParseError {
    /// The chain does not have the `/transport/ip/udp/port` shape.
    #[error("chain must have the form /ip4|ip6/<ip>/udp/<port>[/relay]")]
    Shape,
    /// The transport element is neither `ip4` nor `ip6`.
    #[error("chain transport must be ip4 or ip6 (v1 allows no dns, tcp, or other transports)")]
    UnknownTransport,
    /// The IP element does not parse as an address of the transport's family.
    #[error("chain ip element is malformed or mismatched with its transport")]
    BadIp,
    /// The `udp` element is missing at its position.
    #[error("chain is missing the udp element")]
    MissingUdp,
    /// The port element is not a valid UDP port number.
    #[error("chain port element is malformed")]
    BadPort,
    /// Elements follow the port other than a terminal `relay` marker.
    #[error("chain has trailing elements after the port or relay marker")]
    TrailingElements,
}

impl ChainParseError {
    /// Stable machine-readable error code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Shape => "chain.shape",
            Self::UnknownTransport => "chain.unknown_transport",
            Self::BadIp => "chain.bad_ip",
            Self::MissingUdp => "chain.missing_udp",
            Self::BadPort => "chain.bad_port",
            Self::TrailingElements => "chain.trailing_elements",
        }
    }
}

/// A unified peer address: `peer_id@<chain>` (CX-1).
///
/// Direct and relayed share this one form; relay-internal conn_ids never
/// appear in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PeerAddr {
    peer: NodeId,
    chain: Chain,
}

impl PeerAddr {
    /// Combines a peer identity with one chain.
    #[must_use]
    pub const fn new(peer: NodeId, chain: Chain) -> Self {
        Self { peer, chain }
    }

    /// The peer identity element.
    #[must_use]
    pub const fn peer(&self) -> NodeId {
        self.peer
    }

    /// The chain element.
    #[must_use]
    pub const fn chain(&self) -> Chain {
        self.chain
    }

    /// Canonical text form: `<64 lowercase hex>@<chain>`.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = self.peer.to_hex();
        out.push('@');
        out.push_str(&self.chain.to_text());
        out
    }

    /// Parses the unified `peer_id@<chain>` form.
    pub fn parse(text: &str) -> Result<Self, PeerAddrParseError> {
        let Some((peer_text, chain_text)) = text.split_once('@') else {
            return Err(PeerAddrParseError::MissingAt);
        };
        if chain_text.contains('@') {
            return Err(PeerAddrParseError::MissingAt);
        }
        let peer = NodeId::from_hex(peer_text).map_err(PeerAddrParseError::Peer)?;
        let chain = Chain::parse(chain_text).map_err(PeerAddrParseError::Chain)?;
        Ok(Self { peer, chain })
    }
}

impl fmt::Display for PeerAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_text())
    }
}

impl FromStr for PeerAddr {
    type Err = PeerAddrParseError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

/// Peer-address text decoding failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PeerAddrParseError {
    /// The address has no `@` separator, or has more than one.
    #[error("peer address must be peer_id@<chain> with exactly one @")]
    MissingAt,
    /// The peer_id element is not valid canonical hex.
    #[error("peer address peer_id is invalid: {0}")]
    Peer(#[from] NodeIdHexError),
    /// The chain element is malformed.
    #[error("peer address chain is invalid: {0}")]
    Chain(#[from] ChainParseError),
}

impl PeerAddrParseError {
    /// Stable machine-readable error code.
    ///
    /// Element failures return the leaf code of the failing element
    /// (`node_id.*` or `chain.*`), so one code space covers all forms.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MissingAt => "peer_addr.missing_at",
            Self::Peer(error) => error.code(),
            Self::Chain(error) => error.code(),
        }
    }
}

/// Deduplicates chains by endpoint elements, first occurrence wins (CX-29).
///
/// Engines call this when installing a peer's chain set; order is preserved,
/// so earlier chains keep priority in path selection.
#[must_use]
pub fn dedupe_chains(chains: impl IntoIterator<Item = Chain>) -> Vec<Chain> {
    let mut out: Vec<Chain> = Vec::new();
    for chain in chains {
        if !out.contains(&chain) {
            out.push(chain);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer() -> NodeId {
        NodeId::from_bytes([0xab; 32])
    }

    fn v4() -> SocketAddr {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)), 9000)
    }

    fn v6() -> SocketAddr {
        SocketAddr::new(
            IpAddr::V6("2001:db8::1".parse::<Ipv6Addr>().expect("v6")),
            443,
        )
    }

    #[test]
    fn chain_direct_v4_roundtrip() {
        let chain = Chain::direct(v4());
        assert_eq!(chain.to_text(), "/ip4/192.0.2.1/udp/9000", "case=format");
        assert_eq!(
            Chain::parse("/ip4/192.0.2.1/udp/9000").expect("valid chain"),
            chain,
            "case=parse"
        );
        assert!(!chain.is_relayed(), "case=direct");
    }

    #[test]
    fn chain_direct_v6_roundtrip() {
        let chain = Chain::direct(v6());
        assert_eq!(chain.to_text(), "/ip6/2001:db8::1/udp/443", "case=format");
        assert_eq!(
            Chain::parse("/ip6/2001:db8::1/udp/443").expect("valid chain"),
            chain,
            "case=parse"
        );
        // Expanded input form parses to the same chain elements.
        assert_eq!(
            Chain::parse("/ip6/2001:0db8:0:0:0:0:0:1/udp/443").expect("expanded v6"),
            chain,
            "case=expanded_input"
        );
    }

    #[test]
    fn chain_relayed_roundtrip() {
        let chain = Chain::relayed(v4());
        assert_eq!(
            chain.to_text(),
            "/ip4/192.0.2.1/udp/9000/relay",
            "case=format_v4"
        );
        assert_eq!(
            Chain::parse("/ip4/192.0.2.1/udp/9000/relay").expect("valid relay chain"),
            chain,
            "case=parse_v4"
        );
        assert!(chain.is_relayed(), "case=relayed");

        let chain6 = Chain::relayed(v6());
        assert_eq!(
            chain6.to_text(),
            "/ip6/2001:db8::1/udp/443/relay",
            "case=format_v6"
        );
        assert_eq!(
            chain6.to_text().parse::<Chain>().expect("roundtrip"),
            chain6,
            "case=roundtrip_v6"
        );
    }

    #[test]
    fn chain_parse_rejects_malformed() {
        let cases: &[(&str, ChainParseError)] = &[
            ("", ChainParseError::Shape),
            ("ip4/1.2.3.4/udp/9000", ChainParseError::Shape),
            ("/ip4", ChainParseError::Shape),
            ("/ip4/1.2.3.4", ChainParseError::Shape),
            ("/ip4/1.2.3.4/udp", ChainParseError::Shape),
            (
                "/dns4/example.com/udp/9000",
                ChainParseError::UnknownTransport,
            ),
            ("/tcp/1.2.3.4/udp/9000", ChainParseError::UnknownTransport),
            ("/ip4/999.1.1.1/udp/9000", ChainParseError::BadIp),
            ("/ip4/::1/udp/9000", ChainParseError::BadIp),
            ("/ip6/192.0.2.1/udp/9000", ChainParseError::BadIp),
            ("/ip6/not-an-ip/udp/9000", ChainParseError::BadIp),
            ("/ip4/1.2.3.4/tcp/9000", ChainParseError::MissingUdp),
            ("/ip4/1.2.3.4/udp/abc", ChainParseError::BadPort),
            ("/ip4/1.2.3.4/udp/65536", ChainParseError::BadPort),
            ("/ip4/1.2.3.4/udp/-1", ChainParseError::BadPort),
            (
                "/ip4/1.2.3.4/udp/9000/extra",
                ChainParseError::TrailingElements,
            ),
            (
                "/ip4/1.2.3.4/udp/9000/relay/more",
                ChainParseError::TrailingElements,
            ),
        ];
        for (text, expected) in cases {
            assert_eq!(Chain::parse(text), Err(*expected), "case={text}");
        }
    }

    #[test]
    fn chain_error_codes_are_stable() {
        let cases: &[(ChainParseError, &str)] = &[
            (ChainParseError::Shape, "chain.shape"),
            (ChainParseError::UnknownTransport, "chain.unknown_transport"),
            (ChainParseError::BadIp, "chain.bad_ip"),
            (ChainParseError::MissingUdp, "chain.missing_udp"),
            (ChainParseError::BadPort, "chain.bad_port"),
            (ChainParseError::TrailingElements, "chain.trailing_elements"),
        ];
        for (error, code) in cases {
            assert_eq!(error.code(), *code, "case={code}");
        }
    }

    #[test]
    fn peer_addr_direct_roundtrip() {
        let addr = PeerAddr::new(peer(), Chain::direct(v4()));
        let text = addr.to_text();
        assert_eq!(
            text,
            format!("{}@/ip4/192.0.2.1/udp/9000", peer().to_hex()),
            "case=format"
        );
        assert_eq!(
            PeerAddr::parse(&text).expect("valid peer addr"),
            addr,
            "case=parse"
        );
        assert_eq!(
            text.parse::<PeerAddr>().expect("from_str"),
            addr,
            "case=from_str"
        );
        assert_eq!(addr.peer(), peer(), "case=peer");
        assert_eq!(addr.chain(), Chain::direct(v4()), "case=chain");
    }

    #[test]
    fn peer_addr_relayed_v6_roundtrip() {
        let addr = PeerAddr::new(peer(), Chain::relayed(v6()));
        let text = addr.to_text();
        assert!(
            text.ends_with("@/ip6/2001:db8::1/udp/443/relay"),
            "case=format"
        );
        assert_eq!(
            PeerAddr::parse(&text).expect("valid relayed addr"),
            addr,
            "case=roundtrip"
        );
    }

    #[test]
    fn peer_addr_parse_rejects_malformed() {
        assert_eq!(
            PeerAddr::parse("no-at-sign"),
            Err(PeerAddrParseError::MissingAt),
            "case=no_at"
        );
        assert_eq!(
            PeerAddr::parse(&format!("{}@/ip4/1.2.3.4/udp/1@extra", peer().to_hex())),
            Err(PeerAddrParseError::MissingAt),
            "case=two_ats"
        );
        assert_eq!(
            PeerAddr::parse("@/ip4/1.2.3.4/udp/9000"),
            Err(PeerAddrParseError::Peer(NodeIdHexError::InvalidLength {
                len: 0
            })),
            "case=empty_peer"
        );
        let uppercase_peer = format!("{}@/ip4/1.2.3.4/udp/9000", peer().to_hex().to_uppercase());
        assert!(matches!(
            PeerAddr::parse(&uppercase_peer),
            Err(PeerAddrParseError::Peer(
                NodeIdHexError::UppercaseHex { .. }
            )),
        ));
        assert_eq!(
            PeerAddr::parse(&format!("{}@/tcp/1.2.3.4/udp/9000", peer().to_hex())),
            Err(PeerAddrParseError::Chain(ChainParseError::UnknownTransport)),
            "case=bad_chain"
        );
    }

    #[test]
    fn peer_addr_error_codes_are_stable() {
        assert_eq!(
            PeerAddrParseError::MissingAt.code(),
            "peer_addr.missing_at",
            "case=missing_at"
        );
        assert_eq!(
            PeerAddrParseError::Peer(NodeIdHexError::InvalidLength { len: 0 }).code(),
            "node_id.invalid_length",
            "case=peer_leaf_code"
        );
        assert_eq!(
            PeerAddrParseError::Chain(ChainParseError::BadPort).code(),
            "chain.bad_port",
            "case=chain_leaf_code"
        );
    }

    #[test]
    fn dedupe_chains_first_wins_order_preserved() {
        let a = Chain::direct(v4());
        let b = Chain::relayed(v4());
        let c = Chain::direct(v6());
        let deduped = dedupe_chains([a, b, a, c, b, a]);
        assert_eq!(deduped, vec![a, b, c], "case=dedupe");
        assert_eq!(dedupe_chains([]), Vec::<Chain>::new(), "case=empty");
        assert_eq!(dedupe_chains([a]), vec![a], "case=single");
    }
}
