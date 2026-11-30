//! The owner loop's reply path on real loopback sockets, stepped by the test: replies a
//! handle dropped become `Unclaimed`, with their handles disarmed (12-node.md, rule 17).

use super::*;
use crate::handle::{NodeConn, NodeRecv, NodeSend, NodeTransport};
use futures_util::FutureExt;
use lattice_key::SecretKeyBytes;

/// Longest wait of one condition.
const LIMIT: Duration = Duration::from_secs(5);

async fn owner(seed: u8) -> (Owner, Arc<NodeTransport>) {
    let key = Arc::new(NodeKey::from_secret(SecretKeyBytes::new([seed; 32])));
    let (owner, t) = build(key, "127.0.0.1:0".parse().unwrap(), None)
        .await
        .unwrap();
    (owner, Arc::new(t))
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

/// A connected to B: A's connection and stream, B's stream halves after `hi`.
async fn linked(
    a: &mut Owner,
    b: &mut Owner,
    ta: &Arc<NodeTransport>,
    tb: &Arc<NodeTransport>,
) -> (NodeConn, NodeConn, NodeSend, NodeRecv) {
    let (b_id, b_addr) = (tb.local_id(), tb.local_addr());
    let t = Arc::clone(ta);
    finish(a, b, async move { t.add_peer(b_id, b_addr).await }).await;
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
async fn a_dropped_reader_leaves_no_reply_behind() {
    // Review finding: a read outstanding when its receive half drops still gets a reply.
    let (mut a, ta) = owner(2).await;
    let (mut b, tb) = owner(1).await;
    let (_conn_a, _conn_b, _tx, mut rx) = linked(&mut a, &mut b, &ta, &tb).await;
    assert!(b.replies.is_empty());
    let reading = tokio::spawn(async move {
        let mut buf = [0u8; 8];
        rx.read(&mut buf).await
    });
    pump(&mut a, &mut b, |_, b| b.replies.len() == 1).await;
    reading.abort();
    assert!(
        reading.await.is_err(),
        "the read was cancelled with its stream"
    );
    pump(&mut a, &mut b, |_, b| b.replies.is_empty()).await;
}

#[tokio::test]
async fn an_unclaimed_joined_dial_counts_its_handle_once() {
    // 12-node.md, rule 17: the real path, `tx.send` fails, `wrap::disarm`, `Unclaimed`.
    let (mut a, ta) = owner(2).await;
    let (mut b, tb) = owner(1).await;
    let (b_id, b_addr) = (tb.local_id(), tb.local_addr());
    let t = Arc::clone(&ta);
    finish(
        &mut a,
        &mut b,
        async move { t.add_peer(b_id, b_addr).await },
    )
    .await;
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

#[test]
fn a_repeated_status_wakes_no_handle() {
    // 12-node.md, rule 12: the loop writes a status only when it changed.
    use crate::node::Shown;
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
