//! The home relay of `latticed`: the transport mode at start, live relay changes, and the
//! relay id pin on first contact (specs/10-settings.md, rules 35–40; specs/02-connectivity.md,
//! Relay).

use std::net::SocketAddr;

use anyhow::Context;
use lattice_control::{RelayId, RelayPlan, Resolved};
use lattice_key::{NodeId, NodeKey};
use lattice_link::{HomeRelay, LinkConfig, LinkHandle, Registration, RelayError, RelayStatus};
use lattice_sync_proto::HostPort;
use tokio::sync::watch;

use crate::files::WorkerFiles;

/// The relay the transport registers at: its `host:port` from the config and the address
/// it resolved to. Statuses of other addresses are stale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Home {
    at: HostPort,
    addr: SocketAddr,
}

/// The link config for `resolved`: relay mode at its home relay, else direct.
pub(crate) async fn link_config(
    key: NodeKey,
    resolved: &Resolved,
) -> anyhow::Result<(LinkConfig, Option<Home>)> {
    let listen = resolved.listen();
    Ok(match home_relay(resolved.relay(), listen).await? {
        Some((relay, home)) => (LinkConfig::relay(key, relay, listen), Some(home)),
        None => (LinkConfig::direct_lan(key, listen), None),
    })
}

/// The relay to register at, `None` for direct mode. Without an id in the URL or a pin
/// for this relay, the first `COOKIE` pins one (01-transport.md, Relay rules 25–26).
async fn home_relay(
    plan: &RelayPlan,
    listen: SocketAddr,
) -> anyhow::Result<Option<(HomeRelay, Home)>> {
    let RelayPlan::Relay { at, id } = plan else {
        return Ok(None);
    };
    let addr = lookup(at, listen).await?;
    tracing::info!(relay = %at, %addr, pinned = id.known().is_some(), "home relay");
    let relay = id
        .known()
        .map_or_else(|| HomeRelay::unpinned(addr), |id| HomeRelay::new(addr, id));
    let home = Home {
        at: at.clone(),
        addr,
    };
    Ok(Some((relay, home)))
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

/// Follows the config and the home registration while the transport serves.
///
/// - A new relay applies on the running transport (rule 35). A change of `listen.addr`, or
///   between relay and direct mode, logs `config.restart_needed`: the node carries no
///   direct path in relay mode until ROADMAP M2.5, so the mode is fixed at bind.
/// - An id learned on first contact is written as the pin (rule 39).
/// - A relay id error is logged with its code (rule 40).
pub(crate) async fn follow(
    files: WorkerFiles,
    link: LinkHandle,
    running: Resolved,
    home: Option<Home>,
) {
    let mut config = files.subscribe();
    let mut status = link.home();
    let mut f = Follower {
        files,
        link,
        running,
        home,
        failed: None,
    };
    loop {
        tokio::select! {
            next = next_config(&mut config) => match next {
                Some(next) => f.on_config(next).await,
                None => return,
            },
            Some(s) = next_status(&mut status) => f.on_status(s).await,
        }
    }
}

async fn next_config(rx: &mut watch::Receiver<Resolved>) -> Option<Resolved> {
    rx.changed().await.ok()?;
    Some(rx.borrow_and_update().clone())
}

/// The next home status; never resolves without a home relay or a transport.
async fn next_status(rx: &mut watch::Receiver<Option<RelayStatus>>) -> Option<RelayStatus> {
    loop {
        if rx.changed().await.is_err() {
            return std::future::pending().await;
        }
        if let Some(status) = *rx.borrow_and_update() {
            return Some(status);
        }
    }
}

/// State of [`follow`].
struct Follower {
    files: WorkerFiles,
    link: LinkHandle,
    running: Resolved,
    home: Option<Home>,
    /// The relay id error logged last, so it is logged once.
    failed: Option<RelayError>,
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
            (true, Some((relay, home))) => {
                if self.home.as_ref() != Some(&home) {
                    self.failed = None;
                }
                self.home = Some(home);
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

    async fn on_status(&mut self, status: RelayStatus) {
        let Some(home) = self.home.clone() else {
            return;
        };
        if status.relay() != home.addr {
            return;
        }
        if let Registration::Failed(e) = status.registration() {
            self.log_failure(e, &home.at);
            return;
        }
        self.failed = None;
        if let Some(id) = status.relay_id() {
            self.pin(home.at, id).await;
        }
    }

    /// Rule 39: writes the pin while the config still names this relay without an id.
    async fn pin(&self, at: HostPort, id: NodeId) {
        if self.running.relay().pin_on_first_contact(id).is_none() {
            return;
        }
        match self.files.pin_first_contact(at, id).await {
            Some(Ok(true)) => tracing::info!(relay_id = %id, "relay id pinned (relay.id)"),
            Some(Ok(false)) => {}
            Some(Err(e)) => tracing::warn!(code = e.code(), "relay id pin not written"),
            None => tracing::error!("worker files owner ended; relay id pin not written"),
        }
    }

    /// Rule 40 and specs/02-connectivity.md, rules 22 and 24.
    fn log_failure(&mut self, e: RelayError, at: &HostPort) {
        if self.failed.replace(e) == Some(e) {
            return;
        }
        let explicit = matches!(
            self.running.relay(),
            RelayPlan::Relay {
                id: RelayId::Explicit(_),
                ..
            }
        );
        match e {
            RelayError::IdChanged | RelayError::IdMismatch if explicit => tracing::warn!(
                code = e.code(),
                relay = %at,
                "relay id changed: registration stopped; the id in relay.addr is not this relay's: is it a node address? a relay URL names the relay id"
            ),
            RelayError::IdChanged | RelayError::IdMismatch => tracing::warn!(
                code = e.code(),
                relay = %at,
                "relay id changed: registration stopped; re-pin with `lattice config reset relay.id`; paired decks keep working"
            ),
            RelayError::NoId => tracing::warn!(
                code = e.code(),
                relay = %at,
                "relay sends no id: pin it with `lattice config set relay.addr udp://<id>@{at}`"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ConfigStore;
    use lattice_control::Layers;
    use lattice_files::DirLock;
    use lattice_worker::DecksFile;

    fn id(seed: u8) -> NodeId {
        NodeKey::from_secret(lattice_key::SecretKeyBytes::new([seed; 32])).node_id()
    }

    /// A link handle on loopback; its node is gone, so no call reaches one.
    async fn direct_link() -> LinkHandle {
        let cfg = LinkConfig::direct(
            NodeKey::from_secret(lattice_key::SecretKeyBytes::new([1; 32])),
            "127.0.0.1:0".parse().unwrap(),
        )
        .unwrap();
        lattice_link::bind(cfg).await.unwrap().1
    }

    /// A store whose file names an unpinned relay, and a follower registered there.
    async fn follower(name: &str) -> (std::path::PathBuf, Follower) {
        let root =
            std::env::temp_dir().join(format!("latticed-relay-{name}-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&root));
        let worker = root.join("worker");
        let lock = DirLock::acquire(&worker, crate::runtime::uid()).unwrap();
        let path = worker.join("config.toml");
        std::fs::write(&path, "[relay]\naddr = \"udp://127.0.0.1:7400\"\n").unwrap();
        let store = ConfigStore::load(path, Layers::new("h".into()), lock).unwrap();
        let (files, _) = WorkerFiles::start(store, DecksFile::new(worker.join("decks"))).unwrap();
        let link = direct_link().await;
        let home = Home {
            at: "127.0.0.1:7400".parse().unwrap(),
            addr: "127.0.0.1:7400".parse().unwrap(),
        };
        let f = Follower {
            running: files.current(),
            files,
            link,
            home: Some(home),
            failed: None,
        };
        (root, f)
    }

    fn pinned(f: &Follower) -> RelayId {
        match f.files.current().relay() {
            RelayPlan::Relay { id, .. } => *id,
            RelayPlan::None => RelayId::Unpinned,
        }
    }

    /// specs/10-settings.md, rule 39: the id the socket learned on first contact is written.
    #[tokio::test]
    async fn an_unpinned_relay_is_pinned_from_the_first_contact() {
        let (root, mut f) = follower("pin").await;
        let addr = "127.0.0.1:7400".parse().unwrap();
        let stale = RelayStatus::new(
            "127.0.0.1:7999".parse().unwrap(),
            Some(id(9)),
            Registration::Registering,
        );
        f.on_status(stale).await;
        assert_eq!(
            pinned(&f),
            RelayId::Unpinned,
            "another relay's status is stale"
        );
        let failed = RelayStatus::new(
            addr,
            Some(id(9)),
            Registration::Failed(RelayError::IdChanged),
        );
        f.on_status(failed).await;
        assert_eq!(
            pinned(&f),
            RelayId::Unpinned,
            "a failed registration pins nothing"
        );
        assert_eq!(f.failed, Some(RelayError::IdChanged), "logged once");
        let learned = RelayStatus::new(addr, Some(id(5)), Registration::Registering);
        f.on_status(learned).await;
        assert_eq!(pinned(&f), RelayId::Pinned(id(5)));
        std::fs::remove_dir_all(root).unwrap();
    }

    /// specs/10-settings.md, rule 39, through the link: the home status the node publishes
    /// reaches [`follow`] on the `LinkHandle`, which writes the pin.
    #[tokio::test]
    async fn the_home_status_of_the_link_pins_the_relay() {
        let (root, f) = follower("link").await;
        let addr: SocketAddr = "127.0.0.1:7400".parse().unwrap();
        let key = NodeKey::from_secret(lattice_key::SecretKeyBytes::new([1; 32]));
        let cfg = LinkConfig::relay(
            key,
            HomeRelay::unpinned(addr),
            "127.0.0.1:0".parse().unwrap(),
        );
        let (parts, link) = lattice_link::bind(cfg).await.unwrap();
        let files = f.files.clone();
        tokio::spawn(follow(f.files, link, f.running, f.home));
        parts.port.publish(vec![RelayStatus::home(
            addr,
            Some(id(5)),
            Registration::Registering,
        )]);
        let pinned = async {
            while matches!(
                files.current().relay(),
                RelayPlan::Relay {
                    id: RelayId::Unpinned,
                    ..
                }
            ) {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(std::time::Duration::from_secs(5), pinned)
            .await
            .expect("pinned within 5 s");
        assert!(
            matches!(files.current().relay(), RelayPlan::Relay { id: RelayId::Pinned(p), .. } if *p == id(5))
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
