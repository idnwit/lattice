//! ROADMAP M2.9, M1.9 and M1.4c: pairing end to end, then `latticed` restarts mid-session
//! and the instance survives.
//!
//! Real processes on 127.0.0.1: `latticed-proc`, `latticed` (relay `none`) twice, and the
//! `lattice add-deck` CLI. The deck is in-process (`lattice-deck-core` over QUIC, as the deck
//! GUI runs it): it makes an invite, serves the pairing, saves the worker's contact, and
//! reaches the worker there, then connects (specs/01-pairing.md, Invite flow). The deck keeps the version it
//! held before the restart and resumes with it (06-apps.md, Sync to viewers rules 3–5,
//! 10–11). The same flow over a relay is in `relay.rs`; the shared helpers in `e2e/`.

#![expect(clippy::disallowed_types, reason = "test fake")]

// Inside `cfg(test)` modules so the helpers get the test lint allowances (clippy.toml).
#[cfg(test)]
mod e2e;

#[cfg(test)]
mod restart {
    use std::net::SocketAddr;
    use std::time::Duration;

    use lattice_deck_core::{DeckHost, PairedWorker, WorkerLink};
    use lattice_link::{LinkConfig, LinkHandle};
    use lattice_quic::{QuicConn, QuicTransport};
    use lattice_sync_proto::{Contact, HostPort};
    use tokio::time::Instant;

    use crate::e2e::{Daemons, Relay, STEP, close, deck_key, resume_after_restart, run_terminal};

    /// Typed before the restart; the shell prints `one-42`.
    const FIRST: &[u8] = b"echo one-$((40+2))\r";
    /// Typed after the restart; the shell prints `two-42`.
    const SECOND: &[u8] = b"echo two-$((40+2))\r";

    /// A direct-mode deck transport on a fresh loopback port, and its link handle.
    async fn bind() -> (QuicTransport, LinkHandle) {
        let bind: SocketAddr = "127.0.0.1:0".parse().unwrap();
        let config = LinkConfig::direct(deck_key(), bind).unwrap();
        let (parts, link) = lattice_link::bind(config).await.unwrap();
        (QuicTransport::start(parts).unwrap(), link)
    }

    /// Reaches `worker` at its saved contact and opens a link on the session, until one opens
    /// (the daemon may still bind).
    async fn open_link(worker: &PairedWorker) -> WorkerLink<QuicConn> {
        // Relay `none`: the contact's `host:port` is the worker itself (an IP literal).
        let at = worker.contact.at();
        let ip = at.host().ip().expect("relay none gives an ip:port contact");
        let addr = SocketAddr::new(ip, at.port());
        let deadline = Instant::now() + STEP;
        loop {
            let (transport, link) = bind().await;
            if link.reach(worker.id(), addr, None).await.is_ok() {
                let host = DeckHost::new(transport);
                let open = host.open_link(worker.id());
                if let Ok(Ok(link)) = tokio::time::timeout(Duration::from_secs(5), open).await {
                    return link;
                }
            }
            assert!(Instant::now() < deadline, "no link to the worker");
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_paired_instance_survives_a_latticed_restart() {
        let mut daemons = Daemons::start("rs", Relay::None).await;
        daemons.start_worker().await;
        // The deck side of pairing at a fresh endpoint.
        let (transport, link) = bind().await;
        let at = HostPort::from_addr(link.local_addr()).unwrap();
        let worker = daemons
            .pair(&transport, Contact::new(deck_key().node_id(), at))
            .await;
        drop(transport);
        let want = format!("127.0.0.1:{}", daemons.port);
        assert_eq!(
            worker.contact.at().to_string(),
            want,
            "the worker's contact"
        );
        let mut link = open_link(&worker).await;
        let (iid, after) = run_terminal(&mut link, &daemons.dir, FIRST, "one-42").await;

        daemons.kill_worker();
        drop(link);
        daemons.start_worker().await;
        // Same node key after the restart: the dial pins `worker.id`.
        let mut link = open_link(&worker).await;
        let mut after =
            resume_after_restart(&mut link, iid, after, "one-42", (SECOND, "two-42")).await;
        close(&mut link, iid, &mut after).await;
    }
}
