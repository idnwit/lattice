//! Deterministic tests driven by a no-runtime `block_on`.

use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread;

use lattice_link_contract::NodeId;
use lattice_reliable_contract::{
    CloseReason, ReliableConn, ReliableError, ReliableRecvStream, ReliableSendStream,
};

use crate::{ACCEPT_BACKLOG, MemoryConn, STREAM_QUEUE_LEN, conn_pair};

const A: NodeId = NodeId::from_bytes([1; 32]);
const B: NodeId = NodeId::from_bytes([2; 32]);

struct ThreadWaker(thread::Thread);

impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

fn block_on<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => return output,
            Poll::Pending => thread::park(),
        }
    }
}

fn poll_once<F: Future>(future: Pin<&mut F>) -> Poll<F::Output> {
    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    future.poll(&mut Context::from_waker(&waker))
}

fn pair() -> (MemoryConn, MemoryConn) {
    conn_pair(A, B).expect("broker threads")
}

async fn read_all<R: ReliableRecvStream>(recv: &mut R) -> Result<Vec<u8>, ReliableError> {
    let mut out = Vec::new();
    let mut buf = [0_u8; 3];
    while let Some(len) = recv.read(&mut buf).await? {
        out.extend_from_slice(&buf[..len]);
    }
    Ok(out)
}

#[test]
fn ends_report_each_others_identity() {
    let (a, b) = pair();
    assert_eq!(a.remote_id(), B, "case=a");
    assert_eq!(b.remote_id(), A, "case=b");
}

#[test]
fn opened_stream_carries_bytes_both_ways_then_finish_is_eof() {
    let (a, b) = pair();
    block_on(async {
        let (mut a_send, mut a_recv) = a.open_bi().await.expect("open");
        let (mut b_send, mut b_recv) = b.accept_bi().await.expect("accept");
        a_send.write_all(b"hello").await.expect("write a");
        a_send.write_all(b" world").await.expect("write a");
        a_send.finish().expect("finish a");
        b_send.write_all(b"back").await.expect("write b");
        b_send.finish().expect("finish b");
        assert_eq!(read_all(&mut b_recv).await.expect("read b"), b"hello world");
        assert_eq!(read_all(&mut a_recv).await.expect("read a"), b"back");
    });
}

#[test]
fn reset_preempts_buffered_bytes() {
    let (a, b) = pair();
    block_on(async {
        let (mut send, _recv) = a.open_bi().await.expect("open");
        let (_send, mut recv) = b.accept_bi().await.expect("accept");
        send.write_all(b"unsent").await.expect("write");
        send.reset().expect("reset");
        let mut buf = [0_u8; 8];
        assert_eq!(recv.read(&mut buf).await, Err(ReliableError::Closed));
        assert_eq!(
            send.reset(),
            Err(ReliableError::Closed),
            "case=second-reset"
        );
        assert_eq!(
            send.finish(),
            Err(ReliableError::Closed),
            "case=finish-after"
        );
    });
}

#[test]
fn dropping_an_open_send_half_delivers_buffered_bytes_then_fails() {
    let (a, b) = pair();
    block_on(async {
        let (mut send, _recv) = a.open_bi().await.expect("open");
        let (_send, mut recv) = b.accept_bi().await.expect("accept");
        send.write_all(b"ab").await.expect("write");
        drop(send);
        let mut buf = [0_u8; 8];
        assert_eq!(recv.read(&mut buf).await, Ok(Some(2)), "case=buffered");
        assert_eq!(recv.read(&mut buf).await, Err(ReliableError::Closed));
    });
}

#[test]
fn writes_are_bounded_by_the_stream_queue() {
    let (a, b) = pair();
    block_on(async {
        let (mut send, _recv) = a.open_bi().await.expect("open");
        let (_send, mut recv) = b.accept_bi().await.expect("accept");
        for _ in 0..STREAM_QUEUE_LEN {
            send.write_all(b"x").await.expect("write within bound");
        }
        {
            let blocked = pin!(send.write_all(b"y"));
            assert!(poll_once(blocked).is_pending(), "case=full-queue");
        }
        let mut buf = [0_u8; 1];
        assert_eq!(recv.read(&mut buf).await, Ok(Some(1)));
        send.write_all(b"y").await.expect("write after drain");
    });
}

#[test]
fn close_fails_pending_and_later_operations_on_both_ends() {
    let (a, b) = pair();
    block_on(async {
        let (mut send, _recv) = a.open_bi().await.expect("open");
        let (_send, mut recv) = b.accept_bi().await.expect("accept");
        send.write_all(b"buffered").await.expect("write");
        b.close(CloseReason::Done);
        let mut buf = [0_u8; 8];
        assert_eq!(recv.read(&mut buf).await, Err(ReliableError::Closed));
        assert_eq!(send.write_all(b"x").await, Err(ReliableError::Closed));
        assert!(a.open_bi().await.is_err(), "case=open-after-close");
        assert!(b.accept_bi().await.is_err(), "case=accept-after-close");
    });
}

#[test]
fn pending_accept_fails_when_the_connection_closes() {
    let (a, b) = pair();
    let closer = thread::spawn(move || {
        thread::sleep(std::time::Duration::from_millis(20));
        a.close(CloseReason::Refused);
    });
    assert!(block_on(b.accept_bi()).is_err(), "case=pending-accept");
    closer.join().expect("closer");
}

#[test]
fn cancelled_accept_loses_no_stream() {
    let (a, b) = pair();
    {
        let cancelled = pin!(b.accept_bi());
        assert!(poll_once(cancelled).is_pending(), "case=nothing-opened");
    }
    block_on(async {
        let (mut send, _recv) = a.open_bi().await.expect("open");
        send.write_all(b"kept").await.expect("write");
        send.finish().expect("finish");
        let (_send, mut recv) = b.accept_bi().await.expect("accept");
        assert_eq!(read_all(&mut recv).await.expect("read"), b"kept");
    });
}

#[test]
fn open_fails_once_every_peer_handle_is_dropped() {
    let (a, b) = pair();
    drop(b);
    // The peer broker notices its own handles are gone and exits.
    let result = block_on(async {
        for _ in 0..1000 {
            if a.open_bi().await.is_err() {
                return Err(ReliableError::Closed);
            }
            thread::sleep(std::time::Duration::from_millis(1));
        }
        Ok(())
    });
    assert_eq!(result, Err(ReliableError::Closed));
}

#[test]
fn unaccepted_opens_are_bounded_by_the_accept_backlog() {
    let (a, b) = pair();
    block_on(async {
        let mut opened = Vec::new();
        // The broker holds one stream aside while waiting for an accept.
        for _ in 0..=ACCEPT_BACKLOG {
            opened.push(a.open_bi().await.expect("open within backlog"));
        }
        thread::sleep(std::time::Duration::from_millis(20));
        {
            let blocked = pin!(a.open_bi());
            assert!(poll_once(blocked).is_pending(), "case=full-backlog");
        }
        let _accepted = b.accept_bi().await.expect("accept");
        a.open_bi().await.expect("open after accept");
    });
}
