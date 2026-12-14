//! Deck startup: the data dir, the pinned workers, and the node uplinks.
//!
//! The deck reads the `config.toml` that `lattice pair` or the deck's own
//! add-worker surface wrote (PAIR-15, PAIR-19), starts one `lattice-node`, and
//! binds every pinned worker independently.

use std::net::SocketAddr;
use std::path::PathBuf;

use lattice_deck_model::WorkerId;
use lattice_link_contract::NodeId;
use lattice_node::{NodeOptions, NodeRuntime};
use lattice_pairing::{Config, Role, load_config};

use crate::error::DeckError;
use crate::io::NodeIo;

/// Characters of the peer id a worker without a pinned name shows.
const SHORT_ID_LEN: usize = 12;

/// One pinned worker the deck binds to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PinnedWorker {
    /// Worker peer identity.
    pub(crate) peer: NodeId,
    /// Chrome title: the pinned name, else a short peer id.
    pub(crate) title: String,
}

/// The host version of a worker peer id: the canonical hex peer id.
pub(crate) fn worker_id(peer: NodeId) -> Option<WorkerId> {
    WorkerId::new(&peer.to_hex())
}

/// The startup and add-worker title rule: the pairing name, else the first
/// 12 characters of the peer id hex.
pub(crate) fn worker_title(peer: NodeId, name: Option<&str>) -> String {
    name.map_or_else(
        || peer.to_hex().chars().take(SHORT_ID_LEN).collect(),
        str::to_owned,
    )
}

/// The data dir of PAIR-15: `--data-dir`, else the environment default.
pub(crate) fn data_dir(explicit: Option<PathBuf>) -> Result<PathBuf, DeckError> {
    explicit
        .or_else(lattice_pairing::data_dir)
        .ok_or_else(|| DeckError::usage("no data dir: pass --data-dir or set LATTICE_DATA_DIR"))
}

/// Lists every pinned worker and the explicitly selected active worker.
///
/// A valid deck config with zero pins yields an empty list: the host then
/// shows the first-run empty state (AW-1, RC). `selected` must name a pinned
/// worker; when absent the first pinned worker becomes active in the model.
///
/// # Errors
///
/// The config is not a deck's or `selected` names no pinned worker.
pub(crate) fn pinned_workers(
    config: &Config,
    selected: Option<NodeId>,
) -> Result<(Vec<PinnedWorker>, Option<NodeId>), DeckError> {
    if config.role() != Role::Deck {
        return Err(DeckError::role());
    }
    let pins = config.peers();
    if let Some(peer) = selected
        && !pins.iter().any(|pin| pin.peer_id() == peer)
    {
        return Err(DeckError::usage("--worker names no pinned worker"));
    }
    let workers = pins
        .iter()
        .map(|pin| PinnedWorker {
            peer: pin.peer_id(),
            title: worker_title(pin.peer_id(), pin.name()),
        })
        .collect();
    Ok((workers, selected))
}

/// The relay endpoint: an explicit `--relay` overrides the config's
/// `[relay] addr` (PAIR-36); neither means no relay (PAIR-39).
pub(crate) fn relay(explicit: Option<SocketAddr>, config: &Config) -> Option<SocketAddr> {
    explicit.or(config.relay())
}

/// Everything a started deck needs before the GPUI application runs.
pub(crate) struct Started {
    /// The running node and its persistence boundary.
    pub(crate) io: NodeIo,
    /// Every pinned worker from the startup config snapshot.
    pub(crate) workers: Vec<PinnedWorker>,
    /// The explicit `--worker` selection, when given.
    pub(crate) selected: Option<NodeId>,
    /// The relay endpoint the node registers with, if any.
    pub(crate) relay: Option<SocketAddr>,
}

/// Loads the deck config, starts the node, and lists every pinned worker.
///
/// The node starts from the same config snapshot (LD-5); `--relay` remains a
/// local transport override and does not rewrite `config.toml`.
pub(crate) fn start(
    data_dir: PathBuf,
    bind: SocketAddr,
    explicit_relay: Option<SocketAddr>,
    wanted: Option<NodeId>,
) -> Result<Started, DeckError> {
    let config = load_config(&data_dir).map_err(|error| DeckError::pairing(&error))?;
    let relay = relay(explicit_relay, &config);
    tracing::info!(
        peers = config.peers().len(),
        relay = ?relay,
        "deck config loaded"
    );
    let (workers, selected) = pinned_workers(&config, wanted)?;
    let options = match explicit_relay {
        Some(endpoint) => NodeOptions::new(data_dir.clone(), bind, endpoint),
        None => NodeOptions::configured(data_dir.clone(), bind),
    };
    let node = NodeRuntime::start_with_config(&options, config.clone()).map_err(DeckError::node)?;
    tracing::info!(
        peer = %node.local_id(),
        bind = %bind,
        relay = ?relay,
        workers = workers.len(),
        "deck node started"
    );
    let io = NodeIo::new(data_dir, config, node);
    Ok(Started {
        io,
        workers,
        selected,
        relay,
    })
}

#[cfg(test)]
mod tests {
    use lattice_link_contract::{Chain, PeerAddr};
    use lattice_pairing::PeerPin;

    use super::*;

    fn peer(seed: u8) -> NodeId {
        lattice_identity::NodeKey::from_seed([seed; 32]).node_id()
    }

    fn deck_with(pins: &[(NodeId, Option<&str>)]) -> Config {
        let mut config = Config::new(Role::Deck, Vec::new(), None).expect("deck config");
        for (id, name) in pins {
            let chain = Chain::direct("192.0.2.1:9000".parse().expect("endpoint"));
            let pin = PeerPin::new(
                *id,
                name.map(str::to_owned),
                vec![PeerAddr::new(*id, chain)],
            )
            .expect("pin");
            config.upsert_peer(pin).expect("upsert");
        }
        config
    }

    #[test]
    fn an_explicit_relay_overrides_the_configured_one() {
        let plain = deck_with(&[]);
        let toml = plain.to_toml().expect("toml");
        let configured = Config::parse(&format!(
            "{toml}\n[relay]\naddr = \"udp://198.51.100.7:9000\"\n"
        ))
        .expect("relay config");
        let explicit: SocketAddr = "203.0.113.5:9000".parse().expect("endpoint");
        let from_config: SocketAddr = "198.51.100.7:9000".parse().expect("endpoint");
        assert_eq!(relay(None, &plain), None, "case=none");
        assert_eq!(
            relay(None, &configured),
            Some(from_config),
            "case=configured"
        );
        assert_eq!(
            relay(Some(explicit), &configured),
            Some(explicit),
            "case=explicit"
        );
    }

    #[test]
    fn the_only_pin_is_the_worker_and_its_name_is_the_title() {
        let config = deck_with(&[(peer(7), Some("build box"))]);
        let (workers, selected) = pinned_workers(&config, None).expect("one pin");
        assert_eq!(selected, None, "case=selected");
        assert_eq!(workers.len(), 1, "case=len");
        assert_eq!(workers[0].peer, peer(7), "case=peer");
        assert_eq!(workers[0].title, "build box", "case=title");
    }

    #[test]
    fn an_unnamed_pin_shows_a_short_peer_id() {
        let config = deck_with(&[(peer(7), None)]);
        let (workers, _) = pinned_workers(&config, None).expect("one pin");
        let short: String = peer(7).to_hex().chars().take(SHORT_ID_LEN).collect();
        assert_eq!(workers[0].title, short, "case=short-id");
    }

    #[test]
    fn every_pin_is_bound_and_an_explicit_worker_is_selected() {
        let config = deck_with(&[(peer(7), None), (peer(8), None)]);
        let (workers, selected) = pinned_workers(&config, None).expect("all pins");
        let peers: Vec<NodeId> = workers.iter().map(|worker| worker.peer).collect();
        assert_eq!(peers, [peer(7), peer(8)], "case=all-pins");
        assert_eq!(selected, None, "case=no-selection");
        let (workers, selected) = pinned_workers(&config, Some(peer(8))).expect("chosen");
        assert_eq!(workers.len(), 2, "case=still-all-pins");
        assert_eq!(selected, Some(peer(8)), "case=selected");
        assert!(
            pinned_workers(&config, Some(peer(9))).is_err(),
            "case=unknown"
        );
    }

    #[test]
    fn an_unknown_worker_flag_is_refused() {
        let config = deck_with(&[(peer(7), None)]);
        assert!(
            pinned_workers(&config, Some(peer(9))).is_err(),
            "case=unpinned"
        );
        assert!(
            pinned_workers(&deck_with(&[]), Some(peer(9))).is_err(),
            "case=zero-pins"
        );
    }

    #[test]
    fn zero_pins_is_a_valid_deck_startup() {
        let (workers, selected) = pinned_workers(&deck_with(&[]), None).expect("empty deck");
        assert!(workers.is_empty(), "case=workers");
        assert_eq!(selected, None, "case=selected");
        assert!(
            pinned_workers(&deck_with(&[]), Some(peer(9))).is_err(),
            "case=unknown-with-zero-pins"
        );
    }

    #[test]
    fn a_worker_config_is_refused() {
        let chain = Chain::direct("192.0.2.1:9000".parse().expect("endpoint"));
        let config = Config::new(Role::Worker, vec![chain], None).expect("worker config");
        assert!(pinned_workers(&config, None).is_err(), "case=role");
    }

    #[test]
    fn worker_ids_are_the_canonical_peer_hex() {
        let id = worker_id(peer(7)).expect("64-character hex fits");
        assert_eq!(id.as_str(), peer(7).to_hex(), "case=worker-id");
    }
}
