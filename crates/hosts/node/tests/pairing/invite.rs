//! Pairing by invite between two real nodes over loopback.

use super::*;
use lattice_link_contract::PairingSecret;
use lattice_node::InviteOutcome;

/// The deck's side of a pasted payload.
fn paste(deck: &Site, on_deck: &PairingHandle, payload: &str) -> NodeId {
    let pin = parse_payload(payload, deck.id(), Role::Deck).expect("payload");
    let peer = pin.peer_id();
    on_deck.add(pin).expect("deck add");
    peer
}

fn secret_of(payload: &str) -> PairingSecret {
    let start = payload.find("\"secret\":\"").expect("secret") + 10;
    PairingSecret::from_hex(&payload[start..start + 32]).expect("hex")
}

/// A serving worker whose accepted connections are kept open.
fn serving(worker: &Site, ttl: Duration) -> (NodeHandle, PairingHandle) {
    let (mut node, pairing) = worker.serve(ttl);
    node.serve_testkit().expect("serve");
    (node, pairing)
}

#[test]
fn one_pasted_payload_pairs_both_sides_and_again_over_the_live_connection() {
    let (worker, deck) = (Site::new(Role::Worker), Site::new(Role::Deck));
    let (_worker_node, on_worker) = serving(&worker, DEADLINE);
    let (deck_node, on_deck) = deck.serve(DEADLINE);
    let mut connection = None;
    for case in ["first", "again"] {
        let invite = on_worker.open_invite().expect("invite");
        let before = (worker.config_bytes(), deck.config_bytes());
        assert!(!invite.payload().is_empty(), "case={case}");
        let started = Instant::now();
        let peer = paste(&deck, &on_deck, invite.payload());
        let outcome = invite.wait(DEADLINE).expect("open").expect("ended");
        assert!(
            matches!(outcome, InviteOutcome::Paired { peer, .. } if peer == deck.id()),
            "case={case} {outcome:?}"
        );
        wait_until(case, || state_is(&on_deck, peer, PinState::Paired));
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "case={case}_at_once"
        );
        assert!(
            worker.pinned(deck.id()) && deck.pinned(peer),
            "case={case}_saved"
        );
        let secret = secret_of(invite.payload()).to_hex();
        for site in [&worker, &deck] {
            let file = String::from_utf8(site.config_bytes()).expect("utf8");
            assert!(!file.contains(&secret), "case={case}_no_secret");
        }
        if case == "first" {
            assert!(
                !before.0.windows(9).any(|w| w == b"[[peers]]"),
                "case=not_before"
            );
        }
        let conn = deck_node
            .connect_with_timeout(worker.id(), DEADLINE)
            .expect("connect");
        connection = Some(conn);
    }
    drop(connection);
}

#[test]
fn a_worker_that_restarted_and_forgot_the_deck_pairs_again() {
    let (worker, deck) = (Site::new(Role::Worker), Site::new(Role::Deck));
    let (mut worker_node, on_worker) = serving(&worker, DEADLINE);
    let (_deck_node, on_deck) = deck.serve(DEADLINE);
    let invite = on_worker.open_invite().expect("invite");
    paste(&deck, &on_deck, invite.payload());
    invite.wait(DEADLINE).expect("open").expect("ended");
    wait_until("first", || {
        state_is(&on_deck, worker.id(), PinState::Paired)
    });

    worker_node.shutdown().expect("shutdown");
    drop((worker_node, invite));
    write_config(worker.path(), Role::Worker, worker.port);
    let (_worker_node, on_worker) = serving(&worker, DEADLINE);
    let invite = on_worker.open_invite().expect("invite");
    paste(&deck, &on_deck, invite.payload());
    let outcome = invite.wait(DEADLINE).expect("open");
    assert!(
        matches!(outcome, Some(InviteOutcome::Paired { .. })),
        "case=again {outcome:?}"
    );
    wait_until("again", || {
        state_is(&on_deck, worker.id(), PinState::Paired)
    });
}

#[test]
fn a_wrong_secret_pairs_nothing_and_a_cancel_restores_the_deck() {
    let (worker, deck) = (Site::new(Role::Worker), Site::new(Role::Deck));
    let (_worker_node, on_worker) = serving(&worker, DEADLINE);
    let (deck_node, on_deck) = deck.serve(DEADLINE);
    let invite = on_worker.open_invite().expect("invite");
    let secret = secret_of(invite.payload()).to_hex();
    let wrong = invite.payload().replace(&secret, &"0".repeat(32));
    let before = (worker.config_bytes(), deck.config_bytes());
    let peer = paste(&deck, &on_deck, &wrong);
    let waited = invite.wait(Duration::from_millis(1500)).expect("open");
    assert_eq!(waited, None, "case=refused");
    on_deck.cancel(peer);
    assert!(
        state_is(&on_deck, peer, PinState::Expired { kept: false }),
        "case=cancelled"
    );
    wait_until("removed", || deck_node.peer_status(peer).is_none());
    assert_eq!((worker.config_bytes(), deck.config_bytes()), before);
}

#[test]
fn a_write_that_fails_reports_config_io_on_that_side() {
    for side in ["worker", "deck"] {
        let (worker, deck) = (Site::new(Role::Worker), Site::new(Role::Deck));
        let (_worker_node, on_worker) = serving(&worker, DEADLINE);
        let (_deck_node, on_deck) = deck.serve(DEADLINE);
        let invite = on_worker.open_invite().expect("invite");
        let failing = if side == "worker" { &worker } else { &deck };
        let writable = std::fs::metadata(failing.path())
            .expect("dir")
            .permissions();
        let read_only = std::fs::Permissions::from_mode(0o500);
        std::fs::set_permissions(failing.path(), read_only).expect("chmod");
        let peer = paste(&deck, &on_deck, invite.payload());
        let outcome = invite.wait(DEADLINE).expect("open").expect("ended");
        let failed = PinState::Failed {
            code: "config.io",
            kept: false,
        };
        if side == "deck" {
            wait_until(side, || state_is(&on_deck, peer, failed));
        } else {
            let want = InviteOutcome::Failed { code: "config.io" };
            assert_eq!(outcome, want, "case={side}");
        }
        std::fs::set_permissions(failing.path(), writable).expect("restore");
        assert!(!failing.pinned(if side == "worker" { deck.id() } else { peer }));
    }
}

/// An `invite` request whose answer was read.
fn invite_client(worker: &Site) -> (ControlClient, String) {
    let mut client = ControlClient::connect(worker.path())
        .expect("connect")
        .expect("running");
    client.send("invite", "").expect("send");
    let answer = client.line(DEADLINE).expect("answer");
    let payload = answer.strip_prefix("ok ").expect("ok").to_owned();
    (client, payload)
}

#[test]
fn the_socket_invite_is_replaced_and_closes_with_its_client() {
    let (worker, deck) = (Site::new(Role::Worker), Site::new(Role::Deck));
    let (_worker_node, _) = serving(&worker, DEADLINE);
    let (_deck_node, on_deck) = deck.serve(DEADLINE);
    let (mut first, _) = invite_client(&worker);
    let (second, payload) = invite_client(&worker);
    assert_eq!(first.line(DEADLINE).expect("replaced"), "replaced");
    drop(second);
    // The node sees the client leave within its poll.
    std::thread::sleep(Duration::from_millis(500));
    let peer = paste(&deck, &on_deck, &payload);
    std::thread::sleep(Duration::from_millis(1500));
    assert!(!worker.pinned(deck.id()), "case=closed_invite");
    on_deck.cancel(peer);

    let (mut third, payload) = invite_client(&worker);
    paste(&deck, &on_deck, &payload);
    let answer = third.line(DEADLINE).expect("paired");
    assert!(
        answer.starts_with(&format!("paired {} ", deck.id())),
        "case=paired {answer}"
    );
}

#[test]
fn an_invite_nobody_uses_times_out_and_a_deck_opens_none() {
    let (worker, deck) = (Site::new(Role::Worker), Site::new(Role::Deck));
    let (_worker_node, on_worker) = serving(&worker, Duration::from_millis(200));
    let (_deck_node, _) = deck.serve(DEADLINE);
    let invite = on_worker.open_invite().expect("invite");
    let outcome = invite.wait(DEADLINE).expect("open");
    assert_eq!(outcome, Some(InviteOutcome::Timeout), "case=timeout");
    let mut client = ControlClient::connect(deck.path())
        .expect("connect")
        .expect("running");
    client.send("invite", "").expect("send");
    let answer = client.line(DEADLINE).expect("answer");
    assert_eq!(answer, "error node.not_running", "case=deck");
}
