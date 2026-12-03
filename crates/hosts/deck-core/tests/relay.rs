//! ROADMAP M2.13 and M1.9 over a relay: a terminal runs end to end through a local
//! `lattice-relay`, and an instance survives a `latticed` restart there.
//!
//! Real processes on 127.0.0.1: `lattice-relay`, `latticed-proc`, `latticed --relay
//! udp://…`, and the `lattice add-deck` CLI. The deck is in-process (`lattice-deck-core` over
//! a relay-mode QUIC transport registered at the same relay, as the deck GUI binds it with
//! `lattice.connectivity.relay`): its contact is the relay, it serves the pairing there, and
//! it reaches the worker through its home registration (specs/02-connectivity.md, rule 19b).
//! The direct-mode flow is in `restart.rs`; the shared helpers in `e2e/`.

#![expect(clippy::disallowed_types, reason = "test fake")]

// Inside `cfg(test)` modules so the helpers get the test lint allowances (clippy.toml).
#[cfg(test)]
mod e2e;

#[cfg(test)]
mod relay {
    use std::net::SocketAddr;
    use std::time::Duration;

    use lattice_app::InstancePhase;
    use lattice_deck_core::{PairedWorker, WorkerLink};
    use lattice_link::{HomeRelay, LinkConfig, LinkHandle, Registration};
    use lattice_quic::{QuicConn, QuicTransport};
    use lattice_sync_proto::{Contact, HostPort};
    use lattice_transport::{PathKind, Transport};
    use tokio::time::Instant;

    use crate::e2e::{Daemons, Relay, STEP, close, deck_key, resume_after_restart, run_terminal};

    /// Typed first; the shell prints `lattice-42`.
    const FIRST: &[u8] = b"echo lattice-$((40+2))\r";
    /// Typed after the restart; the shell prints `again-42`.
    const SECOND: &[u8] = b"echo again-$((40+2))\r";

    /// A paired worker and the deck that holds it: one relay-mode transport for the whole
    /// test, as the deck keeps one registration per relay.
    struct RelayDeck {
        transport: QuicTransport,
        /// The node's relay status; it reaches the worker.
        link: LinkHandle,
        relay: SocketAddr,
        worker: PairedWorker,
    }

    impl RelayDeck {
        /// Binds the deck at `relay`, waits for its registration, and pairs with the worker
        /// over the relay. Both contacts are the relay's `host:port`.
        async fn pair(daemons: &Daemons) -> Self {
            let relay = daemons.relay.expect("a local relay");
            let bind: SocketAddr = "127.0.0.1:0".parse().unwrap();
            let config = LinkConfig::relay(deck_key(), HomeRelay::unpinned(relay), bind);
            let (parts, link) = lattice_link::bind(config).await.unwrap();
            let transport = QuicTransport::start(parts).unwrap();
            let mut status = link.home();
            let registered = status.wait_for(|s| {
                s.is_some_and(|s| matches!(s.registration(), Registration::Registered { .. }))
            });
            tokio::time::timeout(STEP, registered)
                .await
                .unwrap()
                .unwrap();
            let at = HostPort::from_addr(relay).unwrap();
            let contact = Contact::new(deck_key().node_id(), at.clone());
            let worker = daemons.pair(&transport, contact).await;
            assert_eq!(worker.contact.at(), &at, "the worker hands out its relay");
            Self {
                transport,
                link,
                relay,
                worker,
            }
        }

        /// Reaches the worker through the relay and connects until a link opens (the
        /// daemon may still register).
        async fn open_link(&self) -> WorkerLink<QuicConn> {
            let id = self.worker.id();
            let deadline = Instant::now() + STEP;
            loop {
                let reach = self.link.reach(id, self.relay, None);
                if let Ok(Ok(reached)) = tokio::time::timeout(Duration::from_secs(10), reach).await
                    && let Ok(conn) = self.transport.connect(id).await
                {
                    assert_eq!(reached.kind(), PathKind::Relay, "linked over the relay");
                    let local = deck_key().node_id();
                    let open = WorkerLink::open(conn, local, id);
                    if let Ok(Ok(link)) = tokio::time::timeout(Duration::from_secs(5), open).await {
                        return link;
                    }
                }
                assert!(Instant::now() < deadline, "no link to the worker");
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        }
    }

    /// The manual smoke run, checked in: pair over the relay, create a terminal, type, see
    /// the output, close.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_terminal_runs_over_the_relay() {
        let mut daemons = Daemons::start("rt", Relay::Local).await;
        daemons.start_worker().await;
        let deck = RelayDeck::pair(&daemons).await;
        let mut link = deck.open_link().await;
        let (iid, mut state) = run_terminal(&mut link, &daemons.dir, FIRST, "lattice-42").await;
        assert_eq!(state.count("lattice-42"), 1);
        assert_eq!(state.phase(iid), Some(InstancePhase::Running));
        close(&mut link, iid, &mut state).await;
    }

    /// `a_paired_instance_survives_a_latticed_restart` (`restart.rs`) over the relay: the
    /// restarted worker registers again under the same key, and the deck dials it there.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_paired_instance_survives_a_latticed_restart_over_the_relay() {
        let mut daemons = Daemons::start("rr", Relay::Local).await;
        daemons.start_worker().await;
        let deck = RelayDeck::pair(&daemons).await;
        let mut link = deck.open_link().await;
        let (iid, after) = run_terminal(&mut link, &daemons.dir, FIRST, "lattice-42").await;

        daemons.kill_worker();
        drop(link);
        daemons.start_worker().await;
        let mut link = deck.open_link().await;
        let resumed = (SECOND, "again-42");
        let mut after = resume_after_restart(&mut link, iid, after, "lattice-42", resumed).await;
        close(&mut link, iid, &mut after).await;
    }
}
