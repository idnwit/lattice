//! Reply values become the channel ends a handle is built from: each gets its close latch,
//! drop signals and read channel, and the loop starts waiting for them (12-node.md, rules
//! 17, 18 and 20).
//!
//! A reply nobody receives drops its ends, and so ends the connection or stream as a
//! dropped handle would.

use super::{ConnParts, Owner, Reply, SignalFuture, StreamParts, Wake};
use crate::msg::{
    ConnKey, NewConn, NewStream, READ_CHUNKS, ReadItem, SendEnd, Shown, Signal, Value,
};
use lattice_transport::CloseReason;
use quinn_proto::StreamId;
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot, watch};

/// Names one receive half's read channel.
pub(super) type ReadKey = (ConnKey, StreamId);

/// The loop's ends of one connection's channels.
pub(super) struct ConnChans {
    /// Shared with every handle; the loop's copy keeps the latch alive.
    close: Arc<watch::Sender<Option<CloseReason>>>,
    /// The connection's status (rule 12).
    pub(super) status: watch::Sender<Shown>,
}

/// Writes a connection's status; an unchanged value wakes no handle (rule 12).
pub(super) fn publish_status(tx: &watch::Sender<Shown>, shown: Shown) {
    tx.send_if_modified(|now| {
        let changed = *now != shown;
        *now = shown;
        changed
    });
}

/// Waits for the close latch of `conn` (rule 18).
fn on_close(conn: ConnKey, mut rx: watch::Receiver<Option<CloseReason>>) -> SignalFuture {
    Box::pin(async move {
        let reason = rx
            .wait_for(Option::is_some)
            .await
            .ok()
            .and_then(|now| *now)?;
        Some(Wake::Signal(Signal::Close { conn, reason }))
    })
}

/// Waits for a connection's last drop: sent with the latch value, or dropped unsent with
/// no close (rule 20).
fn on_conn_drop(conn: ConnKey, rx: oneshot::Receiver<Option<CloseReason>>) -> SignalFuture {
    Box::pin(async move {
        let close = rx.await.unwrap_or_default();
        Some(Wake::Signal(Signal::ConnDropped { conn, close }))
    })
}

/// Waits for the send half's end: `finish` sends, a drop without it resets (rule 18).
fn on_send_end(conn: ConnKey, stream: StreamId, rx: oneshot::Receiver<()>) -> SignalFuture {
    Box::pin(async move {
        let end = match rx.await {
            Ok(()) => SendEnd::Finish,
            Err(_) => SendEnd::Reset,
        };
        Some(Wake::Signal(Signal::SendEnded { conn, stream, end }))
    })
}

/// Waits until the receive half of `key` dropped: its read channel closed (rule 17).
fn on_reader_gone(key: ReadKey, tx: mpsc::Sender<ReadItem>) -> SignalFuture {
    Box::pin(async move {
        tx.closed().await;
        Some(Wake::ReaderGone(key))
    })
}

/// Waits until the read channel of `key` has room: `Node`'s credit for it ran out (rule
/// 17).
fn on_room(key: ReadKey, tx: mpsc::Sender<ReadItem>) -> SignalFuture {
    Box::pin(async move {
        // A gone receiver: the receive half dropped, and its own wait says so.
        drop(tx.reserve().await.ok()?);
        Some(Wake::Room(key))
    })
}

impl Owner {
    /// Builds the reply a handle receives.
    pub(super) fn wrap(&mut self, value: Value) -> Reply {
        match value {
            Value::Done(r) => Value::Done(r),
            Value::Conn(r) => Value::Conn(r.map(|c| self.conn_parts(c))),
            Value::Stream(r) => Value::Stream(r.map(|s| self.stream_parts(s))),
            Value::Datagram(r) => Value::Datagram(r),
            Value::Probe(a) => Value::Probe(a),
            Value::Link(r) => Value::Link(r),
        }
    }

    fn conn_parts(&mut self, c: NewConn) -> ConnParts {
        let chans = match self.conns.get(&c.key) {
            Some(chans) => chans,
            None => {
                let (close, close_rx) = watch::channel(None);
                let shown = Shown {
                    link: c.link,
                    ended: None,
                };
                let (status, _) = watch::channel(shown);
                self.signals.push(on_close(c.key, close_rx));
                let chans = ConnChans {
                    close: Arc::new(close),
                    status,
                };
                self.conns.entry(c.key).or_insert(chans)
            }
        };
        let (dropped, dropped_rx) = oneshot::channel();
        let parts = ConnParts {
            key: c.key,
            peer: c.peer,
            cmd: self.cmd_tx.clone(),
            close: chans.close.clone(),
            status: chans.status.subscribe(),
            datagram_max: c.datagram_max,
            dropped,
        };
        self.signals.push(on_conn_drop(c.key, dropped_rx));
        parts
    }

    fn stream_parts(&mut self, s: NewStream) -> StreamParts {
        let (conn, stream) = (s.conn, s.id);
        let (ended, ended_rx) = oneshot::channel();
        let (reads_tx, reads) = mpsc::channel(READ_CHUNKS);
        self.signals.push(on_send_end(conn, stream, ended_rx));
        self.signals
            .push(on_reader_gone((conn, stream), reads_tx.clone()));
        self.reads.insert((conn, stream), reads_tx);
        StreamParts {
            conn,
            id: stream,
            cmd: self.cmd_tx.clone(),
            ended,
            reads,
        }
    }

    /// Hands one pushed read to its receive half. `Node` pushes only within the credit,
    /// so the channel has room; after the end or an error the loop forgets the channel.
    pub(super) fn push_read(&mut self, key: ReadKey, item: ReadItem) {
        let last = !matches!(item, Ok(Some(_)));
        if let Some(tx) = self.reads.get(&key) {
            let sent = tx.try_send(item);
            // A closed channel: the reader dropped, and its own wait says so.
            debug_assert!(
                !matches!(sent, Err(mpsc::error::TrySendError::Full(_))),
                "a read pushed past the credit"
            );
        }
        if last {
            self.reads.remove(&key);
        }
    }

    /// `Node` spent the credit of `key`: wait for room (rule 17).
    pub(super) fn read_full(&mut self, key: ReadKey) {
        if let Some(tx) = self.reads.get(&key) {
            self.signals.push(on_room(key, tx.clone()));
        }
    }

    /// The input a wake gives `Node`. A read channel's room is read now, when only the
    /// loop can shrink it; a dropped receive half's channel is forgotten.
    pub(super) fn wake_input(&mut self, wake: Wake) -> Option<Signal> {
        match wake {
            Wake::Signal(signal) => Some(signal),
            Wake::Room((conn, stream)) => {
                let room = self.reads.get(&(conn, stream))?.capacity();
                Some(Signal::ReadRoom { conn, stream, room })
            }
            Wake::ReaderGone((conn, stream)) => {
                self.reads.remove(&(conn, stream));
                Some(Signal::RecvDropped { conn, stream })
            }
        }
    }
}
