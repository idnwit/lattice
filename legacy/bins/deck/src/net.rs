//! The deck's one transport (specs/core/01-connectivity.md, rules 6–11; specs/core/01-connectivity.md, rule
//! 19b; D66). No NSH: the pairing and link tasks drive it.
//!
//! [`DeckNet::bind`] binds a direct-only transport: the deck has no home relay and registers
//! at none (D66). Pairing and links dial from it through the one connect method,
//! [`lattice_conn::connect`]: [`LinkHandle::reach`] on the worker's contact, then `connect` on
//! its session (15-link.md, rule 19). The link's handle trusts the paired workers
//! ([`crate::trust`]). `direct` changes live ([`DeckNet::set_direct`]), called only by the
//! connectivity owner ([`crate::connectivity`]).

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use lattice_deck_core::{DeckFiles, PairedWorker, WorkerLink, pair_worker};
use lattice_key::NodeId;
use lattice_link::{Direct, LinkConfig, LinkHandle};
use lattice_quic::{QuicConn, QuicTransport};
use lattice_sync_proto::{ConnectInfo, PAIR_TIMEOUT};
use lattice_transport::Transport;
use tokio::sync::watch;

use crate::data::host_name;

/// The deck's transport and what it was bound with.
pub(crate) struct DeckNet {
    files: DeckFiles,
    transport: Arc<QuicTransport>,
    /// The node's address and statuses; it reaches workers.
    link: LinkHandle,
    /// The paired workers' NodeIds, which the link trusts.
    paired: watch::Sender<Vec<NodeId>>,
    /// The direct setting it was bound with.
    bound_direct: bool,
}

/// The link's `direct` switch for the setting (13-path-control.md, rule 37).
pub(crate) fn direct_of(on: bool) -> Direct {
    if on { Direct::On } else { Direct::Off }
}

impl DeckNet {
    /// Binds the deck transport on `0.0.0.0:0` with the deck key, direct only.
    ///
    /// # Errors
    ///
    /// A code: `deck.key`, or the transport's.
    pub(crate) async fn bind(files: DeckFiles) -> Result<Self, String> {
        let settings = files.settings();
        let key = files.node_key().map_err(|_| "deck.key".to_owned())?;
        let bind = SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), 0);
        let config = LinkConfig::direct_lan(key, bind).with_direct(direct_of(settings.direct()));
        let code = |e: lattice_transport::TransportError| e.code().to_owned();
        let (parts, link) = lattice_link::bind(config).await.map_err(code)?;
        let transport = QuicTransport::start(parts).map_err(code)?;
        let (paired, list) = watch::channel(crate::trust::paired(&files).unwrap_or_default());
        tokio::spawn(crate::trust::follow(link.clone(), list));
        tracing::info!(direct = settings.direct(), "deck transport bound");
        Ok(Self {
            files,
            transport: Arc::new(transport),
            link,
            paired,
            bound_direct: settings.direct(),
        })
    }

    /// The direct setting it was bound with.
    pub(crate) fn bound_direct(&self) -> bool {
        self.bound_direct
    }

    /// Turns direct paths on or off, live (13-path-control.md, rule 37).
    pub(crate) async fn set_direct(&self, on: bool) {
        if self.link.set_direct(direct_of(on)).await {
            tracing::info!("direct paths set");
        } else {
            tracing::warn!(
                code = "transport.closed",
                "direct not applied: the node is gone"
            );
        }
    }

    /// A worker paired: the link trusts the new list (15-link.md › Handle).
    pub(crate) fn workers_changed(&self) {
        crate::trust::reread(&self.files, &self.paired);
    }

    /// Pairs with the worker `info` names: connects through the one connect method, runs the
    /// pair request within `PAIR_TIMEOUT`, and saves the worker before it returns
    /// (specs/core/01-connectivity.md, rules 6–11a).
    ///
    /// # Errors
    ///
    /// A code: `transport.unresolved`, the transport's or the link's, `pair.denied`,
    /// `pair.timeout`, `deck.workers_write`.
    pub(crate) async fn pair(&self, info: &ConnectInfo) -> Result<PairedWorker, String> {
        let conn = lattice_conn::connect(&self.link, self.transport.as_ref(), info.contact())
            .await
            .map_err(|e| e.code().to_owned())?;
        let files = self.files.clone();
        let save = move |w: &PairedWorker| {
            files
                .add_worker(w)
                .map_err(|_| "deck.workers_write".to_owned())
        };
        let deck = self.transport.local_id();
        let deadline = tokio::time::sleep(PAIR_TIMEOUT);
        let paired = pair_worker(&conn, info, deck, &host_name(), save, deadline).await?;
        self.workers_changed();
        Ok(paired)
    }

    /// Opens a link to `worker` at its saved contact through the one connect method.
    ///
    /// # Errors
    ///
    /// A code: `transport.unresolved`, the transport's, or the link's.
    pub(crate) async fn dial(&self, worker: &PairedWorker) -> Result<WorkerLink<QuicConn>, String> {
        let conn = lattice_conn::connect(&self.link, self.transport.as_ref(), &worker.contact)
            .await
            .map_err(|e| e.code().to_owned())?;
        let local = self.transport.local_id();
        WorkerLink::open(conn, local, worker.id())
            .await
            .map_err(|e| e.code().to_owned())
    }

    /// The deck transport.
    pub(crate) fn transport(&self) -> &Arc<QuicTransport> {
        &self.transport
    }
}

#[cfg(test)]
mod tests;
