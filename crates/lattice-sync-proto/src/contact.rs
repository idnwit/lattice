//! How peers reach a node: [`Contact`] (specs/01-pairing.md, Contact; D49).
//!
//! A peer record is always `(NodeId, Contact)`; the node id is never inside the contact.

use std::fmt;
use std::net::SocketAddr;
use std::str::FromStr;

use lattice_key::NodeId;
use serde::{Deserialize, Serialize};

use crate::host::{Host, HostError, HostPort};

/// Scheme of a relay contact in text form.
const UDP_SCHEME: &str = "udp://";

/// Hex digits of a node id shown at each end of its short form.
const SHORT_DIGITS: usize = 4;

/// A node's public address: its home relay's canonical `host:port` and the relay id
/// (specs/02-connectivity.md, rule 17).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PublicAddr {
    at: HostPort,
    relay_id: NodeId,
}

impl PublicAddr {
    /// The relay at `at` whose key is `relay_id`.
    pub fn new(at: HostPort, relay_id: NodeId) -> Self {
        Self { at, relay_id }
    }

    /// The relay's canonical `host:port`.
    pub fn at(&self) -> &HostPort {
        &self.at
    }

    /// The relay's key: the dialer registers with it, never with a first-contact id
    /// (specs/02-connectivity.md, rule 23).
    pub fn relay_id(&self) -> NodeId {
        self.relay_id
    }
}

/// How peers reach a node (glossary). The variant is the scheme.
///
/// Wire form (postcard): tag 0 `Relay{host, port, relay_id}`, tag 1 `Direct(SocketAddr)`.
/// Decoding refuses a non-canonical host and port 0. Text form, in files:
/// `udp://<relay id>@<host>:<port>` or `<ip>:<port>`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "ContactWire", into = "ContactWire")]
pub enum Contact {
    /// The node's public address at its home relay.
    Relay(PublicAddr),
    /// Relay `none`: the node's `ip:port`.
    Direct(SocketAddr),
}

/// The postcard shape of [`Contact`]. Variant order is the wire tag.
#[derive(Serialize, Deserialize)]
enum ContactWire {
    Relay {
        host: String,
        port: u16,
        relay_id: NodeId,
    },
    Direct(SocketAddr),
}

impl TryFrom<ContactWire> for Contact {
    type Error = HostError;

    fn try_from(wire: ContactWire) -> Result<Self, HostError> {
        Ok(match wire {
            ContactWire::Relay {
                host,
                port,
                relay_id,
            } => {
                let at = HostPort::new(host.parse::<Host>()?, port)?;
                Self::Relay(PublicAddr::new(at, relay_id))
            }
            ContactWire::Direct(addr) => Self::Direct(addr),
        })
    }
}

impl From<Contact> for ContactWire {
    fn from(c: Contact) -> Self {
        match c {
            Contact::Relay(p) => Self::Relay {
                host: p.at.host().to_string(),
                port: p.at.port(),
                relay_id: p.relay_id,
            },
            Contact::Direct(addr) => Self::Direct(addr),
        }
    }
}

impl Contact {
    /// UI form: `relay.example.com:7400 · 7f3a…c91e` (relay `host:port` · short id of `node`,
    /// the node this contact reaches), or `<ip>:<port>`.
    pub fn ui(&self, node: &NodeId) -> String {
        match self {
            Self::Relay(p) => format!("{} · {}", p.at, short_id(node)),
            Self::Direct(addr) => addr.to_string(),
        }
    }
}

/// A node id's first and last 4 hex digits: `7f3a…c91e`.
pub fn short_id(node: &NodeId) -> String {
    let hex = node.to_string();
    let head: String = hex.chars().take(SHORT_DIGITS).collect();
    let tail: String = hex
        .chars()
        .skip(hex.len().saturating_sub(SHORT_DIGITS))
        .collect();
    format!("{head}…{tail}")
}

impl fmt::Display for Contact {
    /// The text form used in files.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Relay(p) => write!(f, "{UDP_SCHEME}{}@{}", p.relay_id, p.at),
            Self::Direct(addr) => write!(f, "{addr}"),
        }
    }
}

/// A contact text that is not in canonical form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("contact is not canonical")]
pub struct ContactError;

impl FromStr for Contact {
    type Err = ContactError;

    /// Accepts only the text form [`fmt::Display`] writes.
    fn from_str(s: &str) -> Result<Self, ContactError> {
        let Some(rest) = s.strip_prefix(UDP_SCHEME) else {
            let addr: SocketAddr = s.parse().map_err(|_| ContactError)?;
            return (addr.to_string() == s)
                .then_some(Self::Direct(addr))
                .ok_or(ContactError);
        };
        let (id, at) = rest.split_once('@').ok_or(ContactError)?;
        let relay_id: NodeId = id.parse().map_err(|_| ContactError)?;
        // `NodeId` parses upper case too; the text form is lower case only.
        if relay_id.to_string() != id {
            return Err(ContactError);
        }
        let at: HostPort = at.parse().map_err(|_| ContactError)?;
        Ok(Self::Relay(PublicAddr::new(at, relay_id)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_key::{NodeKey, SecretKeyBytes};

    fn id(seed: u8) -> NodeId {
        NodeKey::from_secret(SecretKeyBytes::new([seed; 32])).node_id()
    }

    fn relay(at: &str) -> Contact {
        Contact::Relay(PublicAddr::new(at.parse().unwrap(), id(3)))
    }

    #[test]
    fn contact_text_roundtrips() {
        let cases = [
            relay("relay.example.com:7400"),
            relay("[2001:db8::1]:7400"),
            Contact::Direct("10.0.0.2:7441".parse().unwrap()),
            Contact::Direct("[2001:db8::1]:7441".parse().unwrap()),
        ];
        for c in cases {
            let text = c.to_string();
            assert_eq!(text.parse::<Contact>(), Ok(c.clone()), "case={text}");
        }
        assert!(
            relay("[2001:db8::1]:7400")
                .to_string()
                .ends_with("@[2001:db8::1]:7400")
        );
    }

    #[test]
    fn contact_text_rejects_non_canonical_forms() {
        let hex = id(3).to_string();
        for case in [
            format!("udp://{hex}@Relay.example.com:7400"),
            format!("udp://{hex}@relay.example.com:0"),
            format!("udp://{}@relay.example.com:7400", hex.to_uppercase()),
            format!("udp://{hex}relay.example.com:7400"),
            "udp://xyz@relay.example.com:7400".to_owned(),
            "relay.example.com:7400".to_owned(),
            "[::1]".to_owned(),
        ] {
            assert_eq!(case.parse::<Contact>(), Err(ContactError), "case={case}");
        }
    }

    #[test]
    fn the_ui_form_shows_the_relay_and_the_short_node_id() {
        let node = id(9);
        let hex = node.to_string();
        let want = format!(
            "relay.example.com:7400 · {}…{}",
            &hex[..4],
            &hex[hex.len() - 4..]
        );
        assert_eq!(relay("relay.example.com:7400").ui(&node), want);
        let direct = Contact::Direct("10.0.0.2:7441".parse().unwrap());
        assert_eq!(direct.ui(&node), "10.0.0.2:7441");
    }

    #[test]
    fn contact_wire_refuses_a_non_canonical_host() {
        for (host, port) in [("Relay.example.com", 7400), ("127.1", 7400), ("a.com", 0)] {
            let wire = ContactWire::Relay {
                host: host.to_owned(),
                port,
                relay_id: id(3),
            };
            let bytes = postcard::to_allocvec(&wire).unwrap();
            assert!(
                postcard::from_bytes::<Contact>(&bytes).is_err(),
                "case={host}:{port}"
            );
        }
    }
}
