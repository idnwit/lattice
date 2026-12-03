//! A simulated NAT in front of one node (13-path-control.md, rules 30, 31; Limitations 9):
//! its mapping keeps the inside port or takes a new one per destination, and its filter is
//! address-and-port dependent. Pure, no sockets.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, SocketAddr};

/// How a NAT picks the public port of an outbound flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mapping {
    /// The inside port, for every destination: punching works.
    PortPreserving,
    /// A new port per destination (symmetric): what the relay saw is no use to a peer.
    PerDestination,
}

/// First public port a [`Mapping::PerDestination`] NAT hands out.
const FIRST_PORT: u16 = 30_000;

/// One NAT and its tables.
#[derive(Debug, Clone)]
pub struct Nat {
    public: IpAddr,
    inside: SocketAddr,
    mapping: Mapping,
    /// Public port per destination.
    ports: BTreeMap<SocketAddr, u16>,
    /// `(public port, remote)` pairs the inside sent to: the only ones let in.
    open: BTreeSet<(u16, SocketAddr)>,
    next: u16,
}

impl Nat {
    /// A NAT at `public` in front of `inside`.
    pub fn new(public: IpAddr, inside: SocketAddr, mapping: Mapping) -> Self {
        Self {
            public,
            inside,
            mapping,
            ports: BTreeMap::new(),
            open: BTreeSet::new(),
            next: FIRST_PORT,
        }
    }

    /// The inside address.
    pub fn inside(&self) -> SocketAddr {
        self.inside
    }

    /// The public IP.
    pub fn public(&self) -> IpAddr {
        self.public
    }

    /// An outbound datagram to `to`: its public source; the flow is let in from then on.
    pub fn out(&mut self, to: SocketAddr) -> SocketAddr {
        let port = match self.ports.get(&to) {
            Some(port) => *port,
            None => {
                let port = match self.mapping {
                    Mapping::PortPreserving => self.inside.port(),
                    Mapping::PerDestination => {
                        let port = self.next;
                        self.next = self.next.wrapping_add(1).max(FIRST_PORT);
                        port
                    }
                };
                self.ports.insert(to, port);
                port
            }
        };
        self.open.insert((port, to));
        SocketAddr::new(self.public, port)
    }

    /// An inbound datagram from `from` to `to`: the inside address when `to` is this NAT
    /// and its port sent to `from` before.
    pub fn into_inside(&self, from: SocketAddr, to: SocketAddr) -> Option<SocketAddr> {
        let ours = to.ip() == self.public && self.open.contains(&(to.port(), from));
        ours.then_some(self.inside)
    }

    /// The NAT reboots: every mapping and filter entry is gone. A port-preserving NAT maps
    /// the same port again; a per-destination one hands out new ones.
    pub fn reset(&mut self) {
        self.ports.clear();
        self.open.clear();
    }
}
