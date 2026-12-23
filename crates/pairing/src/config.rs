use crate::error::{PairingError, Result};
use crate::payload::valid_name;
use lattice_identity::x25519_public;
use lattice_link_contract::{Chain, NodeId, PeerAddr};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::net::SocketAddr;

/// The role of the local node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Runs processes and never dials decks during pairing.
    Worker,
    /// Controls workers and dials paired workers.
    Deck,
}

/// One pinned peer entry in `config.toml`.
///
/// Construction is fallible and enforces exactly the rules `Config::parse`
/// enforces on `[[peers]]` entries: the peer id is a valid connectivity
/// identity, the name follows the pairing name rules, and every pinned address
/// embeds the peer id. What is valid in memory is valid on disk, always.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerPin {
    peer_id: NodeId,
    name: Option<String>,
    addresses: Vec<PeerAddr>,
}

impl PeerPin {
    /// Builds a pin, validating every pin invariant.
    ///
    /// # Errors
    /// `config.parse` when the peer id is not a valid connectivity identity,
    /// the name violates the pairing name rules, or an address embeds a
    /// different peer id.
    pub fn new(peer_id: NodeId, name: Option<String>, addresses: Vec<PeerAddr>) -> Result<Self> {
        if x25519_public(&peer_id).is_err() {
            return Err(PairingError::ConfigParse);
        }
        if !valid_name(name.as_deref()) {
            return Err(PairingError::ConfigParse);
        }
        if addresses.iter().any(|address| address.peer() != peer_id) {
            return Err(PairingError::ConfigParse);
        }
        Ok(Self {
            peer_id,
            name,
            addresses,
        })
    }

    /// The pinned peer identity.
    #[must_use]
    pub const fn peer_id(&self) -> NodeId {
        self.peer_id
    }

    /// The pinned optional display name.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// The pinned peer addresses.
    #[must_use]
    pub fn addresses(&self) -> &[PeerAddr] {
        &self.addresses
    }

    /// Chains extracted from the pinned addresses.
    #[must_use]
    pub fn chains(&self) -> Vec<Chain> {
        self.addresses
            .iter()
            .map(|address| address.chain())
            .collect()
    }
}

/// One startup connectivity pin: peer identity plus externally supplied chains.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupPin {
    /// The pinned peer identity.
    pub peer_id: NodeId,
    /// The pinned chains in configured order.
    pub chains: Vec<Chain>,
}

/// Largest advertised chain count in one configuration.
///
/// The bound keeps the rendered `lattice pair` payload far below
/// [`crate::MAX_PAIR_PAYLOAD_BYTES`] in the worst case: 16 relayed IPv6 chain
/// texts (at most 60 bytes each) embedded as `peer_id@chain` addresses plus a
/// 64-character name of 4-byte characters render under 2,500 bytes of the
/// 4,096-byte budget. Runtime addr-exchange limits are independent of this
/// configuration bound.
pub const MAX_CONFIG_CHAINS: usize = 16;

/// Validated minimal pairing node configuration.
///
/// Every constructor and mutation enforces the same invariants as
/// [`Config::parse`], so a `Config` value is always serializable into a file
/// that loads cleanly: worker nodes advertise at least one chain, the optional
/// node name follows the pairing name rules, and pinned peers are usable for
/// the local role — a deck's peers always carry at least one dialable address,
/// because the deck always dials the worker (PAIR-8, PAIR-9, PAIR-16).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    role: Role,
    name: Option<String>,
    chains: Vec<Chain>,
    relay: Option<SocketAddr>,
    /// `Some` when a `[worker]` table is present, even an empty one
    /// (PAIR-48).
    project_roots: Option<Vec<String>>,
    peers: Vec<PeerPin>,
}

/// The only scheme of `[relay] addr` (PAIR-37).
const RELAY_SCHEME: &str = "udp://";

impl Config {
    /// Builds an empty configuration for `role`, advertised `chains`, and
    /// optional node `name`.
    ///
    /// # Errors
    /// `config.parse` when a worker carries no chains, the chains exceed
    /// [`MAX_CONFIG_CHAINS`], or the name violates the pairing name rules.
    pub fn new(role: Role, chains: Vec<Chain>, name: Option<String>) -> Result<Self> {
        let config = Self {
            role,
            name,
            chains,
            relay: None,
            project_roots: None,
            peers: Vec::new(),
        };
        config.validate()?;
        Ok(config)
    }

    /// The local node role.
    #[must_use]
    pub const fn role(&self) -> Role {
        self.role
    }

    /// The optional node display name, used as the payload name of
    /// `lattice pair` (PAIR-34).
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// Bare chains advertised by this node.
    #[must_use]
    pub fn chains(&self) -> &[Chain] {
        &self.chains
    }

    /// The optional `[relay] addr` endpoint (PAIR-36); `None` configures no
    /// relay, so registration does not run (PAIR-39). It is local transport
    /// configuration and never enters a peer payload (PAIR-40).
    #[must_use]
    pub const fn relay(&self) -> Option<SocketAddr> {
        self.relay
    }

    /// Replaces `[relay] addr` with the `udp://host:port` text, or removes the
    /// table with `None` (PAIR-57, PAIR-58).
    ///
    /// # Errors
    /// `config.parse` when the text violates PAIR-37; the relay is then
    /// unchanged.
    pub fn set_relay(&mut self, addr: Option<&str>) -> Result<()> {
        self.relay = addr.map(parse_relay).transpose()?;
        Ok(())
    }

    /// The additional project roots of `[worker] project_roots`
    /// (PAIR-43); empty when no `[worker]` table is present. They only add
    /// to the home root (PAIR-45).
    #[must_use]
    pub fn project_roots(&self) -> &[String] {
        self.project_roots.as_deref().unwrap_or(&[])
    }

    /// Pinned peers in configured order.
    #[must_use]
    pub fn peers(&self) -> &[PeerPin] {
        &self.peers
    }

    /// Inserts or replaces one peer pin.
    ///
    /// Re-pairing an existing peer updates `name` and `addresses` while keeping
    /// the peer pinned. Returns whether an existing pin was replaced.
    ///
    /// # Errors
    /// `config.parse` when the pin is unusable for the local role: a deck's
    /// peer must carry at least one dialable address (PAIR-16). On error the
    /// configuration is unchanged.
    pub fn upsert_peer(&mut self, pin: PeerPin) -> Result<bool> {
        if self.role == Role::Deck && pin.addresses.is_empty() {
            return Err(PairingError::ConfigParse);
        }
        if let Some(existing) = self
            .peers
            .iter_mut()
            .find(|existing| existing.peer_id == pin.peer_id)
        {
            existing.name = pin.name;
            existing.addresses = pin.addresses;
            Ok(true)
        } else {
            self.peers.push(pin);
            Ok(false)
        }
    }

    /// Converts the pinned set into the connectivity startup pin model.
    #[must_use]
    pub fn startup_pins(&self) -> Vec<StartupPin> {
        self.peers
            .iter()
            .map(|peer| StartupPin {
                peer_id: peer.peer_id,
                chains: peer.chains(),
            })
            .collect()
    }

    /// Parses and validates TOML configuration text.
    ///
    /// Unknown fields, malformed identities or chains, schema violations, and
    /// invalid names are `config.parse`; duplicated peer ids are
    /// `config.duplicate`.
    ///
    /// # Errors
    /// Returns the stable config error class for the violated rule.
    pub fn parse(text: &str) -> Result<Self> {
        let raw: RawConfig = toml::from_str(text).map_err(|_| PairingError::ConfigParse)?;
        Self::from_raw(raw)
    }

    /// Serializes this configuration as TOML.
    ///
    /// # Errors
    /// `config.parse` when serialization fails. The validated data model makes
    /// this impossible in practice; the error is still explicit, never a
    /// silent fallback.
    pub fn to_toml(&self) -> Result<String> {
        let raw = RawConfig {
            node: RawNode {
                role: self.role,
                name: self.name.clone(),
                chains: self.chains.iter().map(Chain::to_text).collect(),
            },
            relay: self.relay.map(|addr| RawRelay {
                addr: format!("{RELAY_SCHEME}{addr}"),
            }),
            worker: self.project_roots.as_ref().map(|roots| RawWorker {
                project_roots: roots.clone(),
            }),
            peers: self
                .peers
                .iter()
                .map(|peer| RawPeer {
                    peer_id: peer.peer_id.to_hex(),
                    name: peer.name.clone(),
                    addresses: peer.addresses.iter().map(PeerAddr::to_text).collect(),
                })
                .collect(),
        };
        toml::to_string(&raw).map_err(|_| PairingError::ConfigParse)
    }

    /// The schema invariants every in-memory configuration satisfies, identical
    /// on the load path and on every write path.
    pub(crate) fn validate(&self) -> Result<()> {
        if self.role == Role::Worker && self.chains.is_empty() {
            return Err(PairingError::ConfigParse);
        }
        if self.chains.len() > MAX_CONFIG_CHAINS {
            return Err(PairingError::ConfigParse);
        }
        if !valid_name(self.name.as_deref()) {
            return Err(PairingError::ConfigParse);
        }
        if self.role == Role::Deck && self.peers.iter().any(|peer| peer.addresses.is_empty()) {
            return Err(PairingError::ConfigParse);
        }
        if self.role == Role::Deck && self.project_roots.is_some() {
            return Err(PairingError::ConfigParse);
        }
        if self
            .project_roots
            .iter()
            .flatten()
            .any(|root| !std::path::Path::new(root).is_absolute())
        {
            return Err(PairingError::ConfigParse);
        }
        Ok(())
    }

    fn from_raw(raw: RawConfig) -> Result<Self> {
        let mut chains = Vec::with_capacity(raw.node.chains.len());
        for chain in &raw.node.chains {
            chains.push(Chain::parse(chain).map_err(|_| PairingError::ConfigParse)?);
        }

        let mut seen = BTreeSet::new();
        let mut peers = Vec::with_capacity(raw.peers.len());
        for raw_peer in raw.peers {
            let peer_id =
                NodeId::from_hex(&raw_peer.peer_id).map_err(|_| PairingError::ConfigParse)?;
            if !seen.insert(peer_id) {
                return Err(PairingError::ConfigDuplicate);
            }
            let mut addresses = Vec::with_capacity(raw_peer.addresses.len());
            for address in &raw_peer.addresses {
                addresses.push(PeerAddr::parse(address).map_err(|_| PairingError::ConfigParse)?);
            }
            peers.push(PeerPin::new(peer_id, raw_peer.name, addresses)?);
        }
        let relay = raw
            .relay
            .map(|relay| parse_relay(&relay.addr))
            .transpose()?;
        let config = Self {
            role: raw.node.role,
            name: raw.node.name,
            chains,
            relay,
            project_roots: raw.worker.map(|worker| worker.project_roots),
            peers,
        };
        config.validate()?;
        Ok(config)
    }
}

/// Parses `udp://host:port` with an IP-literal host and a nonzero port
/// (PAIR-37); anything else is `config.parse` (PAIR-38).
///
/// A DNS host is refused until the PAIR-37 open question on names is
/// decided.
fn parse_relay(text: &str) -> Result<SocketAddr> {
    let addr: SocketAddr = text
        .strip_prefix(RELAY_SCHEME)
        .and_then(|rest| rest.parse().ok())
        .ok_or(PairingError::ConfigParse)?;
    if addr.port() == 0 {
        return Err(PairingError::ConfigParse);
    }
    Ok(addr)
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    node: RawNode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    relay: Option<RawRelay>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    worker: Option<RawWorker>,
    #[serde(default)]
    peers: Vec<RawPeer>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawNode {
    role: Role,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    chains: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRelay {
    addr: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawWorker {
    #[serde(default)]
    project_roots: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPeer {
    peer_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    addresses: Vec<String>,
}
