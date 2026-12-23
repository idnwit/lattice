use crate::config::{PeerPin, Role};
use crate::error::{PairingError, Result};
use lattice_identity::{NodeKey, x25519_public};
use lattice_link_contract::{Chain, NodeId, PairingSecret, PeerAddr, dedupe_chains};
use serde::{Deserialize, Serialize};

/// Largest accepted serialized peer-payload text, in bytes.
pub const MAX_PAIR_PAYLOAD_BYTES: usize = 4096;

#[derive(Debug, Deserialize)]
struct WirePayload {
    version: serde_json::Value,
    peer_id: String,
    #[serde(default)]
    name: WireName,
    addresses: Vec<String>,
    #[serde(default, deserialize_with = "wire_secret")]
    secret: Option<PairingSecret>,
}

/// The payload `secret`: absent, or a string of 32 lowercase hexadecimal
/// characters. The error carries no part of the value.
fn wire_secret<'de, D>(deserializer: D) -> std::result::Result<Option<PairingSecret>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let text = String::deserialize(deserializer)?;
    PairingSecret::from_hex(&text)
        .map(Some)
        .ok_or_else(|| serde::de::Error::custom("secret"))
}

/// The payload `name` field. Absent means no name; when the key is present at
/// all, PAIR names it a string, so explicit `null` and every non-string value
/// are invalid payload JSON rather than a silent absent.
#[derive(Debug, Default)]
struct WireName(Option<String>);

impl<'de> Deserialize<'de> for WireName {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct Visitor;
        impl serde::de::Visitor<'_> for Visitor {
            type Value = WireName;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a display name string")
            }

            fn visit_str<E>(self, value: &str) -> std::result::Result<WireName, E> {
                Ok(WireName(Some(value.to_owned())))
            }
        }
        deserializer.deserialize_any(Visitor)
    }
}

#[derive(Serialize)]
struct OwnPayload<'a> {
    version: u8,
    peer_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
    addresses: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    secret: Option<String>,
}

/// Validates whether an optional display name follows the pairing name rules.
///
/// Empty or absent names are valid. Names are never trimmed or normalized.
pub(crate) fn valid_name(name: Option<&str>) -> bool {
    let Some(name) = name else {
        return true;
    };
    name.chars().count() <= 64
        && !name.chars().any(char::is_control)
        && name
            .chars()
            .next()
            .is_none_or(|first| !first.is_whitespace())
        && name
            .chars()
            .next_back()
            .is_none_or(|last| !last.is_whitespace())
}

/// Parses and validates one peer payload against the local identity and role.
///
/// Validation is deliberately pure and bounded. Unknown JSON fields are ignored.
/// Duplicate addresses are removed after validation, first occurrence wins.
///
/// # Errors
///
/// Returns the stable `pair.*` class specified for the first violated rule.
pub fn parse_payload(text: &str, local_peer_id: NodeId, local_role: Role) -> Result<PeerPin> {
    if text.len() > MAX_PAIR_PAYLOAD_BYTES {
        return Err(PairingError::PairJson);
    }
    let wire: WirePayload = serde_json::from_str(text).map_err(|_| PairingError::PairJson)?;
    match &wire.version {
        serde_json::Value::Number(version) if version.as_u64() == Some(1) => {}
        serde_json::Value::Number(_) => return Err(PairingError::PairVersion),
        _ => return Err(PairingError::PairJson),
    }
    let name = wire.name.0;
    if !valid_name(name.as_deref()) {
        return Err(PairingError::PairJson);
    }
    let peer_id = NodeId::from_hex(&wire.peer_id).map_err(|_| PairingError::PairPeerId)?;
    x25519_public(&peer_id).map_err(|_| PairingError::PairPeerId)?;

    let mut embedded = Vec::with_capacity(wire.addresses.len());
    let mut chains = Vec::with_capacity(wire.addresses.len());
    for address in &wire.addresses {
        let parsed = PeerAddr::parse(address).map_err(|_| PairingError::PairAddress)?;
        embedded.push(parsed.peer());
        chains.push(parsed.chain());
    }
    if embedded.iter().any(|embedded| *embedded != peer_id) {
        return Err(PairingError::PairPeerMismatch);
    }
    if chains.is_empty() && local_role == Role::Deck {
        return Err(PairingError::PairNoAddresses);
    }
    if peer_id == local_peer_id {
        return Err(PairingError::PairSelf);
    }
    let chains = dedupe_chains(chains);
    let addresses = chains
        .into_iter()
        .map(|chain| PeerAddr::new(peer_id, chain))
        .collect();
    Ok(PeerPin::new(peer_id, name, addresses)?.with_secret(wire.secret))
}

/// Renders this node's canonical pairing payload.
///
/// Crate-internal building block of [`render_config_payload`], which is the
/// supported public rendering path: it is fed validated config invariants, so
/// a spec-invalid payload can never be emitted. The output is compact JSON in
/// fixed field order `version`, `peer_id`, optional `name`, `addresses`,
/// optional `secret`, followed by exactly one newline. Configured bare chains are embedded with
/// the local peer id as `peer_id@chain`.
#[must_use]
#[expect(
    clippy::expect_used,
    reason = "serializing one fixed-shape struct of strings and vecs is infallible in practice"
)]
pub(crate) fn render_own_payload(
    key: &NodeKey,
    role: Role,
    chains: &[Chain],
    name: Option<&str>,
    secret: Option<&PairingSecret>,
) -> String {
    let peer_id = key.node_id();
    let addresses = if role == Role::Worker {
        chains
            .iter()
            .map(|chain| PeerAddr::new(peer_id, *chain).to_text())
            .collect()
    } else {
        Vec::new()
    };
    let payload = OwnPayload {
        version: 1,
        peer_id: peer_id.to_hex(),
        name: name.filter(|name| !name.is_empty()),
        addresses,
        secret: secret.map(PairingSecret::to_hex),
    };
    let mut out = serde_json::to_string(&payload).expect("fixed-shape payload serializes");
    out.push('\n');
    out
}

/// Renders this node's canonical pairing payload from validated config and identity.
///
/// The payload name is the optional `[node] name` of the configuration (PAIR-34).
#[must_use]
pub fn render_config_payload(config: &crate::config::Config, key: &NodeKey) -> String {
    render(config, key, None)
}

/// [`render_config_payload`] with the secret of an open invite (PAIR-27).
#[must_use]
pub fn render_invite_payload(
    config: &crate::config::Config,
    key: &NodeKey,
    secret: &PairingSecret,
) -> String {
    render(config, key, Some(secret))
}

fn render(config: &crate::config::Config, key: &NodeKey, secret: Option<&PairingSecret>) -> String {
    render_own_payload(key, config.role(), config.chains(), config.name(), secret)
}
