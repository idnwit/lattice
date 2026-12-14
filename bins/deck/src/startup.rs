//! Deck startup: the data dir, the pinned worker, and the node uplink.
//!
//! The deck reads the `config.toml` that `lattice pair` wrote (PAIR-15,
//! PAIR-19), starts one `lattice-node`, and dials its pinned worker.

use std::error::Error;
use std::net::SocketAddr;
use std::path::PathBuf;

use lattice_link_contract::NodeId;
use lattice_node::{NodeConn, NodeDialer, NodeHandle, NodeOptions, NodeRuntime};
use lattice_pairing::{Config, Role, load_config};
use lattice_reliable_contract::ReliableError;
use lattice_reliable_quic::QuicConn;
use lattice_rpc::RpcError;

use crate::uplink::{DialFailure, DialFuture, Uplink};

/// Characters of the peer id a worker without a pinned name shows.
const SHORT_ID_LEN: usize = 12;

/// The pinned worker the deck binds to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PinnedWorker {
    /// Worker peer identity.
    pub(crate) peer: NodeId,
    /// Chrome title: the pinned name, else a short peer id.
    pub(crate) title: String,
}

/// The data dir of PAIR-15: `--data-dir`, else the environment default.
pub(crate) fn data_dir(explicit: Option<PathBuf>) -> Result<PathBuf, Box<dyn Error>> {
    explicit
        .or_else(lattice_pairing::data_dir)
        .ok_or_else(|| "no data dir: pass --data-dir or set LATTICE_DATA_DIR".into())
}

/// Selects the worker to bind: `wanted` when given, else the only pin.
///
/// # Errors
///
/// The config is not a deck's, names no such pin, or pins several workers
/// without `wanted`.
pub(crate) fn pinned_worker(
    config: &Config,
    wanted: Option<NodeId>,
) -> Result<PinnedWorker, Box<dyn Error>> {
    if config.role() != Role::Deck {
        return Err("config.toml is not a deck config: [node] role must be \"deck\"".into());
    }
    let pins = config.peers();
    let pin = match wanted {
        Some(peer) => pins
            .iter()
            .find(|pin| pin.peer_id() == peer)
            .ok_or("--worker names no pinned worker")?,
        None => match pins {
            [pin] => pin,
            [] => return Err("no pinned worker: run `lattice pair` first".into()),
            _ => return Err("several pinned workers: choose one with --worker".into()),
        },
    };
    let peer = pin.peer_id();
    let title = pin.name().map_or_else(
        || peer.to_hex().chars().take(SHORT_ID_LEN).collect(),
        str::to_owned,
    );
    Ok(PinnedWorker { peer, title })
}

/// The relay endpoint: an explicit `--relay` overrides the config's
/// `[relay] addr` (PAIR-36); neither means no relay (PAIR-39).
pub(crate) fn relay(explicit: Option<SocketAddr>, config: &Config) -> Option<SocketAddr> {
    explicit.or(config.relay())
}

/// Loads the deck config, starts the node, and selects the worker.
///
/// The node starts from the same config snapshot (LD-5); the returned relay
/// is the one it registers with, if any.
pub(crate) fn start(
    data_dir: PathBuf,
    bind: SocketAddr,
    explicit_relay: Option<SocketAddr>,
    wanted: Option<NodeId>,
) -> Result<(NodeHandle, PinnedWorker, Option<SocketAddr>), Box<dyn Error>> {
    let config = load_config(&data_dir)?;
    let worker = pinned_worker(&config, wanted)?;
    let relay = relay(explicit_relay, &config);
    let options = match explicit_relay {
        Some(endpoint) => NodeOptions::new(data_dir, bind, endpoint),
        None => NodeOptions::configured(data_dir, bind),
    };
    let node = NodeRuntime::start_with_config(&options, config)?;
    Ok((node, worker, relay))
}

/// The uplink of `peer` through `node`: dials through its dialer, which
/// waits for RL-15 re-dials (RL-27), and follows its status snapshots.
pub(crate) fn uplink(node: &NodeHandle, peer: NodeId) -> Uplink<QuicConn> {
    let dialer = node.dialer();
    Uplink {
        peer,
        dial: Box::new(move || dial(dialer.clone(), peer)),
        status: node.status_watch(),
    }
}

/// Shuts `node` down when the app quits, which on macOS never returns from
/// the run loop.
pub(crate) fn shut_down_on_quit(node: NodeHandle, cx: &mut gpui::App) {
    let mut node = Some(node);
    cx.on_app_quit(move |_| {
        if let Some(mut node) = node.take()
            && let Err(error) = node.shutdown()
        {
            eprintln!("lattice-deck: node shutdown: {error}");
        }
        async {}
    })
    .detach();
}

fn dial(dialer: NodeDialer, peer: NodeId) -> DialFuture<QuicConn> {
    Box::pin(async move {
        dialer
            .connect(peer)
            .await
            .map(NodeConn::into_rpc)
            .map_err(|error| dial_failure(&error))
    })
}

/// RL-15 re-dials only an `Unreachable` dial; anything else is final.
fn dial_failure(error: &RpcError) -> DialFailure {
    match error {
        RpcError::Reliable(ReliableError::Unreachable) => DialFailure::Redialed(error.code()),
        _ => DialFailure::Final(error.code()),
    }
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
        let worker = pinned_worker(&config, None).expect("one pin");
        assert_eq!(worker.peer, peer(7), "case=peer");
        assert_eq!(worker.title, "build box", "case=title");
    }

    #[test]
    fn an_unnamed_pin_shows_a_short_peer_id() {
        let config = deck_with(&[(peer(7), None)]);
        let worker = pinned_worker(&config, None).expect("one pin");
        let short: String = peer(7).to_hex().chars().take(SHORT_ID_LEN).collect();
        assert_eq!(worker.title, short, "case=short-id");
    }

    #[test]
    fn several_pins_need_an_explicit_worker() {
        let config = deck_with(&[(peer(7), None), (peer(8), None)]);
        assert!(pinned_worker(&config, None).is_err(), "case=ambiguous");
        let worker = pinned_worker(&config, Some(peer(8))).expect("chosen");
        assert_eq!(worker.peer, peer(8), "case=chosen");
        assert!(
            pinned_worker(&config, Some(peer(9))).is_err(),
            "case=unknown"
        );
        assert!(pinned_worker(&deck_with(&[]), None).is_err(), "case=no-pin");
    }

    #[test]
    fn a_worker_config_is_refused() {
        let chain = Chain::direct("192.0.2.1:9000".parse().expect("endpoint"));
        let config = Config::new(Role::Worker, vec![chain], None).expect("worker config");
        assert!(pinned_worker(&config, None).is_err(), "case=role");
    }

    #[test]
    fn only_an_unreachable_dial_is_redialed() {
        let unreachable = RpcError::Reliable(ReliableError::Unreachable);
        assert_eq!(
            dial_failure(&unreachable),
            DialFailure::Redialed("reliable.unreachable"),
            "case=unreachable"
        );
        let auth = RpcError::Reliable(ReliableError::Auth);
        assert!(
            matches!(dial_failure(&auth), DialFailure::Final(_)),
            "case=auth"
        );
    }
}
