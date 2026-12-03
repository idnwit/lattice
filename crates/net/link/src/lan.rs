//! The socket shell's LAN candidates (13-path-control.md, rule 26; 12-node.md, rule 19a):
//! each address of an interface that is up and not loopback, in the socket's family, with
//! its port. A socket bound to one IP has only that one. The owner loop lists them at start
//! and on each network change and hands them to `LinkCore::set_lan`.

use std::net::{IpAddr, SocketAddr};

/// The bound socket's LAN lister.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lan {
    bound: SocketAddr,
}

/// One interface address as the policy sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Iface {
    ip: IpAddr,
    up: bool,
}

impl Lan {
    /// The lister for a socket bound at `bound` (its real port).
    pub(crate) fn new(bound: SocketAddr) -> Self {
        Self { bound }
    }

    /// The LAN addresses now; none when the OS cannot list its interfaces.
    pub fn list(&self) -> Vec<SocketAddr> {
        let found = if_addrs::get_if_addrs().unwrap_or_else(|e| {
            tracing::debug!(error = %e, "no interface list");
            Vec::new()
        });
        let ifaces = found.iter().map(|i| Iface {
            ip: i.ip(),
            up: i.is_oper_up(),
        });
        pick(self.bound, ifaces)
    }
}

/// Rule 26's policy over `ifaces`; IPv6 link-local (`fe80::/10`) needs a scope id no peer
/// knows, so it never goes.
fn pick(bound: SocketAddr, ifaces: impl Iterator<Item = Iface>) -> Vec<SocketAddr> {
    let link_local = |ip: IpAddr| match ip {
        IpAddr::V6(v6) => v6.segments().first().is_some_and(|s| s & 0xffc0 == 0xfe80),
        IpAddr::V4(_) => false,
    };
    let usable = |ip: IpAddr| {
        !ip.is_loopback() && !ip.is_unspecified() && !ip.is_multicast() && !link_local(ip)
    };
    if !bound.ip().is_unspecified() {
        return Some(bound).filter(|b| usable(b.ip())).into_iter().collect();
    }
    let mut list: Vec<SocketAddr> = Vec::new();
    for i in ifaces {
        let family = i.ip.is_ipv4() == bound.is_ipv4();
        let addr = SocketAddr::new(i.ip, bound.port());
        if i.up && family && usable(i.ip) && !list.contains(&addr) {
            list.push(addr);
        }
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iface(ip: &str, up: bool) -> Iface {
        Iface {
            ip: ip.parse().expect("ip"),
            up,
        }
    }

    fn addrs(list: &[&str]) -> Vec<SocketAddr> {
        list.iter().map(|a| a.parse().expect("addr")).collect()
    }

    /// Rule 26: up, not loopback nor IPv6 link-local, the socket's family and port;
    /// duplicates drop.
    #[test]
    fn lan_candidates_are_up_non_loopback_interfaces_in_the_family() {
        let ifaces = [
            iface("127.0.0.1", true),
            iface("192.168.1.20", true),
            iface("10.8.0.2", false),
            iface("fe80::1", true),
            iface("192.168.1.20", true),
            iface("2001:db8::5", true),
            iface("172.16.0.4", true),
        ];
        let bound: SocketAddr = "0.0.0.0:4433".parse().expect("addr");
        assert_eq!(
            pick(bound, ifaces.into_iter()),
            addrs(&["192.168.1.20:4433", "172.16.0.4:4433"])
        );
        let v6: SocketAddr = "[::]:4433".parse().expect("addr");
        assert_eq!(pick(v6, ifaces.into_iter()), addrs(&["[2001:db8::5]:4433"]));
    }

    /// Rule 26: a socket bound to one IP has only that one; a loopback bind has none.
    #[test]
    fn a_socket_bound_to_one_ip_lists_only_it() {
        let ifaces = [iface("192.168.1.20", true), iface("172.16.0.4", true)];
        let bound: SocketAddr = "172.16.0.4:9".parse().expect("addr");
        assert_eq!(pick(bound, ifaces.into_iter()), vec![bound]);
        let lo: SocketAddr = "127.0.0.1:9".parse().expect("addr");
        assert!(pick(lo, ifaces.into_iter()).is_empty());
    }
}
