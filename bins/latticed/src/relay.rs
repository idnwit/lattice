//! The home relay of `latticed`: the transport mode at start and live relay changes
//! (specs/features/settings.md, rule 35; specs/core/01-connectivity.md, Relay). A relay has no id (D65).

use std::net::SocketAddr;

use anyhow::Context;
use lattice_control::{RelayAddr, Resolved};
use lattice_key::NodeKey;
use lattice_link::{HomeRelay, LinkConfig, LinkHandle};
use lattice_sync_proto::HostPort;
use tokio::sync::watch;

use crate::files::WorkerFiles;

/// The link config for `resolved`: relay mode at its home relay, else direct.
pub(crate) async fn link_config(key: NodeKey, resolved: &Resolved) -> anyhow::Result<LinkConfig> {
    let listen = resolved.listen();
    Ok(match home_relay(resolved.relay(), listen).await? {
        Some(relay) => LinkConfig::relay(key, relay, listen),
        None => LinkConfig::direct_lan(key, listen),
    })
}

/// The relay to register at, `None` for direct mode.
async fn home_relay(plan: &RelayAddr, listen: SocketAddr) -> anyhow::Result<Option<HomeRelay>> {
    let RelayAddr::Relay { at } = plan else {
        return Ok(None);
    };
    let addr = lookup(at, listen).await?;
    tracing::info!(relay = %at, %addr, "home relay");
    Ok(Some(HomeRelay::new(addr)))
}

/// The first address of `at` in the family of the listen socket.
///
/// TBD: a name that does not resolve fails the start. Should `latticed` retry instead
/// (a boot before the network is up)?
async fn lookup(at: &HostPort, listen: SocketAddr) -> anyhow::Result<SocketAddr> {
    let host = at.host().to_string();
    let addrs = tokio::net::lookup_host((host.as_str(), at.port()))
        .await
        .with_context(|| format!("resolve relay {at}"))?;
    addrs
        .into_iter()
        .find(|a| a.is_ipv4() == listen.is_ipv4())
        .with_context(|| format!("relay {at} has no address of the listen family"))
}

/// Follows the config while the transport serves.
///
/// A new relay applies on the running transport (rule 35). A change of `listen.addr`, or
/// between relay and direct mode, logs `config.restart_needed`: the node carries no direct
/// path in relay mode until ROADMAP M2.5, so the mode is fixed at bind.
pub(crate) async fn follow(files: WorkerFiles, link: LinkHandle, running: Resolved) {
    let mut config = files.subscribe();
    let mut f = Follower { link, running };
    while let Some(next) = next_config(&mut config).await {
        f.on_config(next).await;
    }
}

async fn next_config(rx: &mut watch::Receiver<Resolved>) -> Option<Resolved> {
    rx.changed().await.ok()?;
    Some(rx.borrow_and_update().clone())
}

/// State of [`follow`].
struct Follower {
    link: LinkHandle,
    running: Resolved,
}

impl Follower {
    async fn on_config(&mut self, next: Resolved) {
        if next.listen() != self.running.listen() {
            tracing::warn!(
                code = "config.restart_needed",
                key = "listen.addr",
                "restart latticed to apply"
            );
        }
        if next.relay() != self.running.relay() {
            self.apply_relay(&next).await;
        }
        self.running = next;
    }

    async fn apply_relay(&mut self, next: &Resolved) {
        let relay = match home_relay(next.relay(), next.listen()).await {
            Ok(relay) => relay,
            Err(e) => {
                tracing::warn!(code = "config.restart_needed", error = %format!("{e:#}"), "new relay not applied");
                return;
            }
        };
        let relay_mode = self.link.home().borrow().is_some();
        match (relay_mode, relay) {
            (true, Some(relay)) => {
                // `false`: the node is gone, the daemon is stopping.
                if !self.link.set_home(relay).await {
                    tracing::debug!("relay change after the transport closed");
                }
            }
            (false, None) => {}
            _ => tracing::warn!(
                code = "config.restart_needed",
                key = "relay.addr",
                "switching between relay and direct mode needs a restart (until ROADMAP M2.5)"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// D65: the home relay is its address; the config carries no id to resolve.
    #[tokio::test]
    async fn a_relay_url_resolves_to_its_address_alone() {
        let listen = "0.0.0.0:7441".parse().unwrap();
        let plan: RelayAddr = "udp://127.0.0.1:7400".parse().unwrap();
        let relay = home_relay(&plan, listen).await.unwrap().unwrap();
        assert_eq!(relay.addr(), "127.0.0.1:7400".parse().unwrap());
        assert!(
            home_relay(&RelayAddr::None, listen)
                .await
                .unwrap()
                .is_none()
        );
    }
}
