//! The invite's owner: commands from [`Invites`] (specs/01-pairing.md, rule 3a, Invariant 13).

use super::*;
use crate::invite::EXPIRED;
use tokio::time::timeout;

/// Long enough for any queued command; time is paused, so it costs nothing.
const PATIENCE: Duration = Duration::from_secs(1);

fn fresh() -> PairSecret {
    PairSecret::new([9; 32])
}

/// A `Waiting` invite with `secret`.
fn waiting_with(secret: PairSecret) -> PendingInvite {
    let mut p = PendingInvite::new(secret);
    p.registered(Contact::new(id(1), "192.168.1.9:5000".parse().unwrap()));
    p
}

/// Connects as `peer` and sends nothing yet: its close slot and the worker's pipes.
fn connect(
    tx: &mpsc::UnboundedSender<Scripted>,
    peer: NodeId,
) -> (Closed, (DuplexStream, DuplexStream)) {
    let (w_to_d, d_from_w) = tokio::io::duplex(4096);
    let (d_to_w, w_from_d) = tokio::io::duplex(4096);
    let closed = Closed::default();
    tx.send((peer, d_from_w, d_to_w, closed.clone())).unwrap();
    (closed, (w_to_d, w_from_d))
}

/// A few scheduler turns, so the deck accepts what was sent.
async fn settle() {
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
}

fn saves(log: &Log) -> usize {
    let log = log.lock().unwrap();
    log.iter().filter(|l| l.starts_with("saved")).count()
}

/// Rule 3: a request in flight when the invite is replaced is checked against the new one.
#[tokio::test(start_paused = true)]
async fn a_replaced_invite_refuses_a_request_in_flight_with_the_old_secret() {
    let log = Log::default();
    let (mut srv, invites) = server(&log, false);
    srv.set_invite(waiting());
    with_deck(srv, |tx| async move {
        let (slot, pipes) = connect(&tx, id(2));
        settle().await;
        assert_eq!(closed(&slot), None, "served under the old invite");
        let replaced = timeout(PATIENCE, invites.set(waiting_with(fresh()))).await;
        assert_eq!(replaced, Ok(Ok(())));
        let reply = worker(pipes, id(2), secret(), Script::Request).await;
        assert_eq!(reply, None, "the old secret stopped working");
        assert_eq!(closed(&slot), Some(CloseReason::Refused));
        assert_eq!(phase(&invites).await, Some(InvitePhase::Waiting));
        let (_slot, task) = dial(&tx, id(3), fresh(), Script::Request);
        assert!(matches!(task.await.unwrap(), Some(Message::PairOk { .. })));
    })
    .await;
    assert_eq!(saves(&log), 1, "only the new secret paired");
}

/// Invariant 13: the owner answers commands while every pairing connection is in flight.
#[tokio::test(start_paused = true)]
async fn the_owner_answers_while_every_connection_is_in_flight() {
    let log = Log::default();
    let (mut srv, invites) = server(&log, false);
    srv.set_invite(waiting());
    with_deck(srv, |tx| async move {
        let silent: Vec<_> = (0..MAX_PAIRING_CONNS)
            .map(|_| dial(&tx, id(3), secret(), Script::Silent))
            .collect();
        settle().await;
        assert!(
            silent.iter().all(|(slot, _)| closed(slot).is_none()),
            "all served"
        );
        let read = timeout(Duration::from_millis(10), invites.read()).await;
        assert!(matches!(read, Ok(Ok(Some(_)))), "answered at once");
    })
    .await;
}

/// Invariant 13: once the owner ended, every call fails at once, and a call that waited
/// for a reply wakes with [`PairingGone`].
#[tokio::test(start_paused = true)]
async fn calls_fail_and_never_hang_once_the_owner_ends() {
    let log = Log::default();
    let (srv, invites) = server(&log, false);
    let waiter = tokio::spawn({
        let invites = invites.clone();
        async move { invites.read().await }
    });
    settle().await;
    assert!(!waiter.is_finished(), "queued, waiting for the owner");
    drop(srv);
    let woke = timeout(PATIENCE, waiter).await.expect("never hangs");
    assert_eq!(woke.unwrap().err(), Some(PairingGone));

    let (srv, invites) = server(&log, false);
    let (tx, rx) = mpsc::unbounded_channel::<Scripted>();
    drop(tx);
    let transport = Workers(tokio::sync::Mutex::new(rx));
    let sleep = || tokio::time::sleep(PAIR_TIMEOUT);
    let e = serve_pairings(&transport, srv, sleep).await;
    assert_eq!(e, TransportError::Closed, "the transport closed");
    let gone = Err(PairingGone);
    assert_eq!(timeout(PATIENCE, invites.set(waiting())).await, Ok(gone));
    let read = timeout(PATIENCE, invites.read())
        .await
        .expect("never hangs");
    assert_eq!(read.err(), Some(PairingGone));
    let change = timeout(PATIENCE, invites.change(InviteChange::Expire)).await;
    assert_eq!(change.expect("never hangs").err(), Some(PairingGone));
    assert_eq!(PairingGone.code(), "deck.pairing_endpoint");
}

/// Rule 3a: a caller on a full queue waits for room; the owner then serves every call.
#[tokio::test(start_paused = true)]
async fn a_full_queue_waits_for_the_owner() {
    let log = Log::default();
    let (mut srv, invites) = server(&log, false);
    srv.set_invite(PendingInvite::new(secret()));
    let call = || {
        let invites = invites.clone();
        tokio::spawn(async move { invites.change(InviteChange::Expire).await })
    };
    let mut callers: Vec<_> = (0..INVITE_COMMANDS).map(|_| call()).collect();
    settle().await;
    assert_eq!(invites.capacity(), 0, "the queue is full");
    callers.push(call());
    settle().await;
    assert_eq!(
        invites.capacity(),
        0,
        "the extra call waits outside the queue"
    );
    assert!(callers.iter().all(|c| !c.is_finished()), "all wait");
    with_deck(srv, |tx| async move {
        // Holds the transport open while the owner serves the queue.
        let _tx = tx;
        for caller in callers {
            let got = timeout(PATIENCE, caller).await.expect("served").unwrap();
            let phase = got.unwrap().map(|i| i.phase().clone());
            assert_eq!(phase, Some(InvitePhase::Ended(EXPIRED.to_owned())));
        }
    })
    .await;
}
