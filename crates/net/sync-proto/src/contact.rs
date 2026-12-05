//! How peers reach a node: [`Contact`], the address `udp://<node id>@<host>:<port>`
//! (specs/core/01-connectivity.md, Contact; D54).
//!
//! The node id is always the node addressed. `host:port` is where to send: the node's home
//! relay or the node itself; the address does not say which (specs/core/01-connectivity.md,
//! rule 19a).

use std::fmt;
use std::str::FromStr;

use lattice_key::NodeId;
use serde::{Deserialize, Serialize};

use crate::host::{Host, HostError, HostPort};

/// Text prefix of the `udp` scheme.
const UDP_PREFIX: &str = "udp://";

/// Hex digits of a node id shown at each end of its short form.
const SHORT_DIGITS: usize = 4;

/// The protocol of an address. A later scheme is a new variant (postcard tag order).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Scheme {
    /// QUIC over UDP, through a udp relay or direct (tag 0).
    Udp,
}

/// A node's address (glossary): the node addressed and where to send to reach it.
///
/// Wire form (postcard): `scheme`, `node`, `host`, `port`. Decoding refuses a
/// non-canonical host and port 0. Text form: `udp://<node id>@<host>:<port>`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "ContactWire", into = "ContactWire")]
pub struct Contact {
    scheme: Scheme,
    node: NodeId,
    at: HostPort,
}

/// The postcard shape of [`Contact`]. Field order is the wire order.
#[derive(Serialize, Deserialize)]
struct ContactWire {
    scheme: Scheme,
    node: NodeId,
    host: String,
    port: u16,
}

impl TryFrom<ContactWire> for Contact {
    type Error = HostError;

    fn try_from(wire: ContactWire) -> Result<Self, HostError> {
        let at = HostPort::new(wire.host.parse::<Host>()?, wire.port)?;
        Ok(Self {
            scheme: wire.scheme,
            node: wire.node,
            at,
        })
    }
}

impl From<Contact> for ContactWire {
    fn from(c: Contact) -> Self {
        Self {
            scheme: c.scheme,
            node: c.node,
            host: c.at.host().to_string(),
            port: c.at.port(),
        }
    }
}

impl Contact {
    /// `node`, reached at `at` (its home relay or its own `host:port`) over udp.
    pub fn new(node: NodeId, at: HostPort) -> Self {
        Self {
            scheme: Scheme::Udp,
            node,
            at,
        }
    }

    /// The node addressed: the dialer pins it in TLS.
    pub fn node(&self) -> NodeId {
        self.node
    }

    /// Where to send: a relay or the node itself.
    pub fn at(&self) -> &HostPort {
        &self.at
    }

    /// UI form: `relay.example.com:7400 · 7f3a…c91e` (`host:port` · short node id).
    pub fn ui(&self) -> String {
        format!("{} · {}", self.at, short_id(&self.node))
    }
}

/// A node id's first and last 4 hex digits: `7f3a…c91e`.
fn short_id(node: &NodeId) -> String {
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
        match self.scheme {
            Scheme::Udp => write!(f, "{UDP_PREFIX}{}@{}", self.node, self.at),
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
        let rest = s.strip_prefix(UDP_PREFIX).ok_or(ContactError)?;
        let (id, at) = rest.split_once('@').ok_or(ContactError)?;
        let node: NodeId = id.parse().map_err(|_| ContactError)?;
        // `NodeId` parses upper case too; the text form is lower case only.
        if node.to_string() != id {
            return Err(ContactError);
        }
        let at: HostPort = at.parse().map_err(|_| ContactError)?;
        Ok(Self::new(node, at))
    }
}

#[cfg(test)]
pub(crate) mod tests;
