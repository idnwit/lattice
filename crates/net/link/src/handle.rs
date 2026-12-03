//! The node's operator handle and its owner-side ends (15-link.md › Handle): how a node is
//! bound ([`LinkConfig`], [`bind`]), what the owner task drains ([`LinkPort`]), and what
//! the bins hold ([`LinkHandle`]). Tokio only; the sans-IO `core` never sees it.

use crate::advertise;
use crate::core::link::{Direct, LinkCall, LinkReply, Reached, Trusted};
use crate::core::relay::{HomeRelay, Registration, RelayStatus, RelayTestError};
use crate::lan::Lan;
use crate::socket::LinkSocket;
use lattice_key::{NodeId, NodeKey};
use lattice_transport::TransportError;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot, watch};

/// Pending handle requests per node (12-node.md, rule 16; proposed).
const CALL_CAPACITY: usize = 64;

/// A [`LinkConfig`] was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    /// Direct-only mode binds loopback addresses only.
    NonLoopbackBind,
}

impl ConfigError {
    /// Stable code for logs and the UI.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NonLoopbackBind => "link.non_loopback_bind",
        }
    }
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NonLoopbackBind => f.write_str("direct-only mode binds loopback only"),
        }
    }
}

impl std::error::Error for ConfigError {}

/// Everything needed to bind a node: its key, its home relay or none, its UDP address.
#[derive(Debug)]
pub struct LinkConfig {
    key: Arc<NodeKey>,
    home: Option<HomeRelay>,
    bind: SocketAddr,
    direct: Direct,
}

impl LinkConfig {
    /// Relay mode: registered at `relay` (01-transport.md, Connect sequence).
    pub fn relay(key: NodeKey, relay: HomeRelay, bind: SocketAddr) -> Self {
        Self {
            key: Arc::new(key),
            home: Some(relay),
            bind,
            direct: Direct::On,
        }
    }

    /// Direct-only mode on loopback (ROADMAP M1.5): no relay, no hole punching.
    ///
    /// Security: a worker behind it serves any key that completes the handshake, so this
    /// mode refuses to bind anything but loopback.
    ///
    /// # Errors
    ///
    /// [`ConfigError::NonLoopbackBind`] when `bind` is not a loopback address (`0.0.0.0` and
    /// `[::]` included).
    pub fn direct(key: NodeKey, bind: SocketAddr) -> Result<Self, ConfigError> {
        if !bind.ip().is_loopback() {
            return Err(ConfigError::NonLoopbackBind);
        }
        Ok(Self::direct_lan(key, bind))
    }

    /// Direct-only mode on any address, LAN included (ROADMAP M1.6, M1.7).
    ///
    /// Security: use it only behind a host that checks every peer: the worker's allowlist
    /// (specs/01-pairing.md, rule 12), or a deck that accepts only pairing connections and
    /// checks their secret.
    pub fn direct_lan(key: NodeKey, bind: SocketAddr) -> Self {
        Self {
            key: Arc::new(key),
            home: None,
            bind,
            direct: Direct::On,
        }
    }

    /// Binds with direct paths `direct`; [`Direct::On`] unless set (13-path-control.md,
    /// rule 37).
    pub fn with_direct(self, direct: Direct) -> Self {
        Self { direct, ..self }
    }
}

/// One request of a [`LinkHandle`] to the owner task: a [`LinkCall`] for
/// `LinkCore::command`, answered with its [`LinkReply`] unread (15-link.md › Link API).
#[derive(Debug)]
pub struct PortCall {
    /// The request.
    pub call: LinkCall,
    /// Its answer; dropped when the node is gone.
    pub reply: oneshot::Sender<LinkReply>,
}

/// The owner task's ends of the handle: the request channel and the status watches.
#[derive(Debug)]
pub struct LinkPort {
    calls: mpsc::Receiver<PortCall>,
    all: watch::Sender<Vec<RelayStatus>>,
    home: watch::Sender<Option<RelayStatus>>,
}

impl LinkPort {
    /// The next request; `None` once every handle is gone. Cancel-safe.
    pub async fn recv(&mut self) -> Option<PortCall> {
        self.calls.recv().await
    }

    /// A ready request, without waiting.
    pub fn try_recv(&mut self) -> Option<PortCall> {
        self.calls.try_recv().ok()
    }

    /// Publishes every registration's status, the home relay first when there is one
    /// ([`RelayStatus::is_home`]). The home watch changes only when the home status did
    /// (12-node.md, rule 19).
    pub fn publish(&self, statuses: Vec<RelayStatus>) {
        let first = statuses.first().filter(|s| s.is_home()).copied();
        self.home.send_if_modified(|now| {
            let changed = *now != first;
            *now = first;
            changed
        });
        self.all.send_replace(statuses);
    }
}

/// What `QuicTransport::start` takes: the key, the home relay, the bound socket and the
/// owner's ends of the handle.
#[derive(Debug)]
pub struct LinkParts {
    /// The node key.
    pub key: Arc<NodeKey>,
    /// The home relay; `None` in direct-only mode.
    pub home: Option<HomeRelay>,
    /// The node's one UDP socket.
    pub socket: LinkSocket,
    /// Its LAN candidates' lister (13-path-control.md, rule 26).
    pub lan: Lan,
    /// The owner's ends of the [`LinkHandle`].
    pub port: LinkPort,
    /// Direct paths on or off from the start (13-path-control.md, rule 37).
    pub direct: Direct,
}

/// The node's operator handle (15-link.md › Handle): home relay, relay statuses, trust,
/// the bound address. Holds no strong reference: the node lives while its transport does.
#[derive(Debug, Clone)]
pub struct LinkHandle {
    calls: mpsc::Sender<PortCall>,
    local_addr: SocketAddr,
    all: watch::Receiver<Vec<RelayStatus>>,
    home: watch::Receiver<Option<RelayStatus>>,
}

/// Binds the node's socket for `cfg`: the parts for `QuicTransport::start` and the handle.
///
/// # Errors
///
/// [`TransportError::Io`] when the socket cannot bind.
pub async fn bind(cfg: LinkConfig) -> Result<(LinkParts, LinkHandle), TransportError> {
    let io = |e: std::io::Error| TransportError::Io(e.to_string());
    let socket = LinkSocket::bind(cfg.bind).await.map_err(io)?;
    let local_addr = socket.local_addr().map_err(io)?;
    let first = cfg
        .home
        .map(|h| RelayStatus::home(h.addr(), h.relay_id(), Registration::Registering));
    let (all_tx, all) = watch::channel(first.into_iter().collect());
    let (home_tx, home) = watch::channel(first);
    let (calls_tx, calls) = mpsc::channel(CALL_CAPACITY);
    let handle = LinkHandle {
        calls: calls_tx,
        local_addr,
        all,
        home,
    };
    let port = LinkPort {
        calls,
        all: all_tx,
        home: home_tx,
    };
    let parts = LinkParts {
        key: cfg.key,
        home: cfg.home,
        direct: cfg.direct,
        lan: Lan::new(local_addr),
        socket,
        port,
    };
    Ok((parts, handle))
}

impl LinkHandle {
    /// Registers at `relay` from now on, on the same socket, also on a node bound without
    /// one (specs/10-settings.md, rules 29a, 35). Returns once the statuses show it; `false`
    /// when the node is gone.
    pub async fn set_home(&self, relay: HomeRelay) -> bool {
        self.home_to(Some(relay)).await
    }

    /// Ends the home registration: relay `none` (specs/10-settings.md, rule 29a). While a
    /// dial or a peer path uses it, it stays as an extra registration (15-link.md › Handle).
    /// Returns once the statuses show it; `false` when the node is gone.
    pub async fn clear_home(&self) -> bool {
        self.home_to(None).await
    }

    /// Turns direct paths on or off, at once (13-path-control.md, rule 37): off moves every
    /// link to its relay path on the same connection; on announces our candidates, which
    /// starts a punch round. Returns once applied; `false` when the node is gone.
    pub async fn set_direct(&self, direct: Direct) -> bool {
        matches!(
            self.ask(LinkCall::SetDirect(direct)).await,
            Ok(LinkReply::DirectSet)
        )
    }

    async fn home_to(&self, relay: Option<HomeRelay>) -> bool {
        matches!(
            self.ask(LinkCall::SetHome(relay)).await,
            Ok(LinkReply::HomeSet)
        )
    }

    /// Reaches `node` at a contact's resolved `host:port` with the host's pin for it, if any
    /// (16-link-handshake.md, rules 42–50): a session `Transport::connect` then uses
    /// (15-link.md, rule 19). The link keeps no contact or pin past the call.
    ///
    /// # Errors
    ///
    /// `relay.id_mismatch` when the relay at `addr` shows another id than `pin`, else
    /// `transport.unreachable` at the dial budget; [`TransportError::Closed`] when the
    /// node is gone.
    pub async fn reach(
        &self,
        node: NodeId,
        addr: SocketAddr,
        pin: Option<NodeId>,
    ) -> Result<Reached, TransportError> {
        match self.ask(LinkCall::Reach { node, addr, pin }).await? {
            LinkReply::Reached(r) => r,
            LinkReply::Trusted(_)
            | LinkReply::HomeSet
            | LinkReply::Tested(_)
            | LinkReply::DirectSet => Err(TransportError::Closed),
        }
    }

    /// Runs `Test relay` (specs/02-connectivity.md, rule 28): a `KEEPALIVE` to the home
    /// relay at once, or a `REGISTER` while unregistered. Answers the time to the home
    /// relay's next `PONG` or `REG_OK`.
    ///
    /// # Errors
    ///
    /// `relay.timeout` after `RELAY_TEST_TIMEOUT` (5 s, the core's timer); a stopped home
    /// registration's own code at once; `link.no_home` at once without a home relay;
    /// `transport.closed` when the node is gone.
    pub async fn test_home(&self) -> Result<Duration, RelayTestError> {
        match self.ask(LinkCall::TestHome).await {
            Ok(LinkReply::Tested(r)) => r,
            Ok(_) | Err(_) => Err(RelayTestError::Closed),
        }
    }

    /// Sends `call` to the owner and waits for its answer.
    async fn ask(&self, call: LinkCall) -> Result<LinkReply, TransportError> {
        let (reply, wait) = oneshot::channel();
        self.calls
            .send(PortCall { call, reply })
            .await
            .map_err(|_| TransportError::Closed)?;
        wait.await.map_err(|_| TransportError::Closed)
    }

    /// The home registration's status, updated on each change: the relay id once pinned
    /// (specs/10-settings.md, rule 39), a relay id error. `None` while there is no home
    /// relay; the watch lives as long as the node, across [`Self::set_home`] and
    /// [`Self::clear_home`] (15-link.md › Handle).
    pub fn home(&self) -> watch::Receiver<Option<RelayStatus>> {
        self.home.clone()
    }

    /// Every relay registration's status, the home relay first when there is one
    /// ([`RelayStatus::is_home`]); empty with no home relay until a dial registers at a
    /// peer's relay (specs/02-connectivity.md, Relay status).
    pub fn relay_statuses(&self) -> Vec<RelayStatus> {
        self.all.borrow().clone()
    }

    /// Replaces the trusted set: the host's full paired list (16-link-handshake.md, rules 14,
    /// 32). Over `MAX_TRUSTED` NodeIds it answers [`Trusted::OverCap`] and the previous set
    /// stays.
    ///
    /// # Errors
    ///
    /// [`TransportError::Closed`] when the node is gone.
    pub async fn trust(&self, nodes: Vec<NodeId>) -> Result<Trusted, TransportError> {
        match self.ask(LinkCall::Trust(nodes)).await? {
            LinkReply::Trusted(t) => Ok(t),
            LinkReply::Reached(_)
            | LinkReply::HomeSet
            | LinkReply::Tested(_)
            | LinkReply::DirectSet => Err(TransportError::Closed),
        }
    }

    /// The bound UDP address (resolves a `:0` bind).
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// The IP a peer reaches this node at: the interface that routes to `toward` (the
    /// default route for `None`), unless [`ADVERTISE_ENV`](crate::ADVERTISE_ENV) names one
    /// (specs/01-pairing.md, Addresses).
    ///
    /// # Errors
    ///
    /// The OS error when there is no route, or the override does not parse.
    pub fn advertise_ip(&self, toward: Option<IpAddr>) -> std::io::Result<IpAddr> {
        advertise::advertise_ip(toward)
    }
}

#[cfg(test)]
mod tests;
