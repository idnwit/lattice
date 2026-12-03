//! The owner loop on real loopback sockets, stepped by the test: replies nobody receives
//! and pushed reads (12-node.md, rule 17).

use super::*;
use crate::api::{QuicConn, QuicRecv, QuicSend, QuicTransport};
use futures_util::FutureExt;
use lattice_key::{NodeKey, SecretKeyBytes};
use lattice_link::{LinkConfig, LinkHandle};
use lattice_transport::{Conn, RecvStream, SendStream, Transport};
use std::sync::Arc;

/// Longest wait of one condition.
const LIMIT: Duration = Duration::from_secs(5);

async fn owner(seed: u8) -> (Owner, Arc<QuicTransport>, LinkHandle) {
    let key = NodeKey::from_secret(SecretKeyBytes::new([seed; 32]));
    let cfg = LinkConfig::direct(key, "127.0.0.1:0".parse().unwrap()).unwrap();
    let (parts, link) = lattice_link::bind(cfg).await.unwrap();
    let (owner, t) = build(parts).unwrap();
    (owner, Arc::new(QuicTransport::new(t)), link)
}

/// The address `o` is bound at.
fn addr_of(o: &Owner) -> SocketAddr {
    o.socket.local_addr().unwrap()
}

/// One loop iteration without waiting: inputs, signals, timers, pulls.
fn step(o: &mut Owner) {
    o.more_inputs();
    while let Some(Some(signal)) = o.signals.next().now_or_never() {
        o.on_signal(signal);
    }
    if o.node.deadline().is_some_and(|d| d <= o.now()) {
        o.feed(Input::Timer);
    }
    o.flush();
}

/// Takes the waiting commands and pulls, but no signal: a dropped reply's ends are not
/// seen yet.
fn take_commands(o: &mut Owner) {
    o.more_inputs();
    o.flush();
}

/// Steps both owners, letting the handle tasks run, until `done`.
async fn pump(a: &mut Owner, b: &mut Owner, mut done: impl FnMut(&Owner, &Owner) -> bool) {
    let end = Instant::now() + LIMIT;
    while !done(a, b) {
        assert!(Instant::now() < end, "condition not met within {LIMIT:?}");
        step(a);
        step(b);
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

/// Runs `fut` in a task and pumps until it finished.
async fn finish<T: Send + 'static>(
    a: &mut Owner,
    b: &mut Owner,
    fut: impl Future<Output = T> + Send + 'static,
) -> T {
    let task = tokio::spawn(fut);
    pump(a, b, |_, _| task.is_finished()).await;
    task.await.unwrap()
}

/// A's link reaches B at its address (15-link.md, rule 19).
async fn reach(a: &mut Owner, b: &mut Owner, link: &LinkHandle, tb: &Arc<QuicTransport>) {
    let (b_id, b_addr) = (tb.local_id(), addr_of(b));
    let link = link.clone();
    let reached = finish(a, b, async move { link.reach(b_id, b_addr, None).await }).await;
    reached.unwrap();
}

/// A connected to B: A's connection and stream, B's stream halves after `hi`.
async fn linked(
    a: &mut Owner,
    b: &mut Owner,
    (ta, link): (&Arc<QuicTransport>, &LinkHandle),
    tb: &Arc<QuicTransport>,
) -> (QuicConn, QuicConn, QuicSend, QuicRecv) {
    let b_id = tb.local_id();
    reach(a, b, link, tb).await;
    let t = Arc::clone(tb);
    let accepted = tokio::spawn(async move {
        let (_, conn) = t.accept().await.unwrap();
        let (_tx, mut rx) = conn.accept_bi().await.unwrap();
        let mut buf = [0u8; 2];
        rx.read(&mut buf).await.unwrap();
        (conn, rx)
    });
    let t = Arc::clone(ta);
    let (conn_a, tx) = finish(a, b, async move {
        let conn = t.connect(b_id).await.unwrap();
        let (mut tx, _rx) = conn.open_bi().await.unwrap();
        tx.write_all(b"hi").await.unwrap();
        (conn, tx)
    })
    .await;
    pump(a, b, |_, _| accepted.is_finished()).await;
    let (conn_b, rx) = accepted.await.unwrap();
    (conn_a, conn_b, tx, rx)
}

#[tokio::test]
async fn a_dropped_reader_leaves_no_channel_behind() {
    // 12-node.md, rule 17: a receive half's drop forgets its read channel.
    let (mut a, ta, la) = owner(2).await;
    let (mut b, tb, _lb) = owner(1).await;
    let (_conn_a, _conn_b, _tx, rx) = linked(&mut a, &mut b, (&ta, &la), &tb).await;
    assert_eq!(b.reads.len(), 1);
    drop(rx);
    pump(&mut a, &mut b, |_, b| b.reads.is_empty()).await;
}

#[tokio::test]
async fn a_dropped_joined_dial_reply_counts_its_handle_once() {
    // 12-node.md, rule 17: the real path, `tx.send` fails and the reply's ends drop.
    let (mut a, ta, la) = owner(2).await;
    let (mut b, tb, _lb) = owner(1).await;
    let b_id = tb.local_id();
    reach(&mut a, &mut b, &la, &tb).await;
    let t = Arc::clone(&ta);
    let kept = tokio::spawn(async move { t.connect(b_id).await });
    let t = Arc::clone(&ta);
    let cancelled = tokio::spawn(async move { t.connect(b_id).await });
    pump(&mut a, &mut b, |a, _| a.replies.len() == 2).await;
    cancelled.abort();
    assert!(cancelled.await.is_err(), "the second connect was cancelled");
    pump(&mut a, &mut b, |a, _| a.replies.is_empty()).await;
    let conn = kept.await.unwrap().unwrap();
    for _ in 0..20 {
        step(&mut a);
        step(&mut b);
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(
        a.node.handle_counts(),
        vec![1],
        "one live handle, counted once"
    );
    drop(conn);
    pump(&mut a, &mut b, |a, _| a.node.handle_counts() == vec![0]).await;
}

/// Polls `fut` once and drops it: the call reaches the owner, its reply finds no caller.
fn cancel_after_send<F: Future>(fut: F) {
    let mut fut = std::pin::pin!(fut);
    let waker = futures_util::task::noop_waker();
    let mut cx = std::task::Context::from_waker(&waker);
    assert!(fut.as_mut().poll(&mut cx).is_pending(), "the reply waits");
}

#[tokio::test]
async fn a_dropped_reply_leaves_nothing_open() {
    // 12-node.md, rules 17–18 and invariant 8: the reply's ends drop, so the opened stream
    // is reset; nothing stays open on either node.
    let (mut a, ta, la) = owner(2).await;
    let (mut b, tb, _lb) = owner(1).await;
    let (conn_a, conn_b, _tx, _rx) = linked(&mut a, &mut b, (&ta, &la), &tb).await;
    assert_eq!(a.node.open_streams(), 1);
    cancel_after_send(conn_a.open_bi());
    take_commands(&mut a);
    assert_eq!(
        a.node.open_streams(),
        2,
        "the stream opened, its drop not seen yet"
    );
    let seen = tokio::spawn(async move {
        let (_tx, mut rx) = conn_b.accept_bi().await?;
        rx.read(&mut [0u8; 8]).await
    });
    pump(&mut a, &mut b, |a, _| a.node.open_streams() == 1).await;
    pump(&mut a, &mut b, |_, _| seen.is_finished()).await;
    assert_eq!(seen.await.unwrap(), Err(TransportError::Closed), "reset");
}

#[tokio::test]
async fn a_dropped_dial_reply_keeps_only_the_reused_connection() {
    // 12-node.md, rules 17–18 and invariant 8; D4: the dial's reply finds no caller; the
    // connection stays, held by the reuse table alone.
    let (mut a, ta, la) = owner(2).await;
    let (mut b, tb, _lb) = owner(1).await;
    reach(&mut a, &mut b, &la, &tb).await;
    cancel_after_send(ta.connect(tb.local_id()));
    step(&mut a);
    assert_eq!(a.replies.len(), 1, "the dial waits for its handshake");
    pump(&mut a, &mut b, |a, _| a.replies.is_empty()).await;
    pump(&mut a, &mut b, |a, b| {
        a.node.handle_counts() == vec![0] && b.node.handle_counts().len() == 1
    })
    .await;
}

#[tokio::test]
async fn a_slow_reader_gets_every_byte() {
    // 12-node.md, rule 17 and invariant 19: room in a full read channel wakes the loop.
    const BULK: usize = 200_000;
    let (mut a, ta, la) = owner(2).await;
    let (mut b, tb, _lb) = owner(1).await;
    let (_conn_a, _conn_b, mut tx, mut rx) = linked(&mut a, &mut b, (&ta, &la), &tb).await;
    let writing = tokio::spawn(async move {
        tx.write_all(&vec![3u8; BULK]).await?;
        tx.finish()
    });
    let full = |b: &Owner| b.reads.len() == 1 && b.reads.values().all(|tx| tx.capacity() == 0);
    pump(&mut a, &mut b, |_, b| full(b)).await;
    let reading = tokio::spawn(async move {
        let mut buf = [0u8; 4096];
        let mut got = Vec::new();
        while got.len() < BULK {
            let n = rx.read(&mut buf).await?.expect("no end before every byte");
            got.extend_from_slice(&buf[..n]);
        }
        Ok::<_, TransportError>(got)
    });
    pump(&mut a, &mut b, |_, _| reading.is_finished()).await;
    assert_eq!(reading.await.unwrap(), Ok(vec![3u8; BULK]));
    pump(&mut a, &mut b, |_, _| writing.is_finished()).await;
    assert_eq!(writing.await.unwrap(), Ok(()));
}

#[test]
fn a_repeated_status_wakes_no_handle() {
    // 12-node.md, rule 12: the loop writes a status only when it changed.
    use crate::msg::Shown;
    use lattice_transport::{LinkStatus, PathInfo, PathKind};
    let shown = Shown {
        link: LinkStatus::new(PathInfo::new(PathKind::Relay, Duration::ZERO), true),
        ended: None,
    };
    let (tx, mut rx) = tokio::sync::watch::channel(shown.clone());
    wrap::publish_status(&tx, shown.clone());
    assert!(!rx.has_changed().unwrap(), "same value: no wake");
    let stalled = Shown {
        link: LinkStatus::new(shown.link.path(), false),
        ended: None,
    };
    wrap::publish_status(&tx, stalled.clone());
    assert!(rx.has_changed().unwrap());
    assert_eq!(*rx.borrow_and_update(), stalled);
}

/// 12-node.md, rule 6: one turn takes at most 32 commands, even with no datagram waiting.
#[tokio::test]
async fn a_turn_takes_at_most_32_commands() {
    let (mut o, _t, _l) = owner(9).await;
    for seed in 0..40u8 {
        let peer = NodeKey::from_secret(SecretKeyBytes::new([seed; 32])).node_id();
        let cmd = crate::msg::Cmd::Connect { peer };
        let call = Call { cmd, reply: None };
        o.cmd_tx.try_send(call).unwrap();
    }
    o.more_inputs();
    assert_eq!(o.cmds.len(), 8, "32 of 40 taken");
    o.more_inputs();
    assert!(o.cmds.is_empty());
}
