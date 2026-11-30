//! Reply values become handles here: each gets its close latch and drop signals, and the
//! loop starts waiting for them (12-node.md, rules 18 and 20).

use super::{Owner, SignalFuture};
use crate::handle::{ConnParts, NodeConn, NodeRecv, NodeSend, Reply};
use crate::node::{ConnKey, NewConn, NewStream, Shown, Signal, Value};
use lattice_transport::CloseReason;
use std::sync::Arc;
use tokio::sync::{oneshot, watch};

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
        Some(Signal::Close { conn, reason })
    })
}

/// Waits for a drop signal; a sender dropped unsent was disarmed (rule 17).
fn on_drop<T: Send + 'static>(
    rx: oneshot::Receiver<T>,
    signal: impl FnOnce(T) -> Signal + Send + 'static,
) -> SignalFuture {
    Box::pin(async move { rx.await.ok().map(signal) })
}

/// Takes back the handles of a reply no caller got: no signal follows from them.
pub(super) fn disarm(reply: Reply) {
    match reply {
        Reply::Conn(Ok(conn)) => conn.disarm(),
        Reply::Stream(Ok((send, recv))) => {
            send.disarm();
            recv.disarm();
        }
        _ => {}
    }
}

impl Owner {
    /// Builds the reply a handle receives.
    pub(super) fn wrap(&mut self, value: Value) -> Reply {
        match value {
            Value::Done(r) => Reply::Done(r),
            Value::Conn(r) => Reply::Conn(r.map(|c| self.conn_handle(c))),
            Value::Stream(r) => Reply::Stream(r.map(|s| self.stream_handles(s))),
            Value::Read(r) => Reply::Read(r),
            Value::Datagram(r) => Reply::Datagram(r),
            Value::Probe(a) => Reply::Probe(a),
            Value::Pin(p) => Reply::Pin(p),
        }
    }

    fn conn_handle(&mut self, c: NewConn) -> NodeConn {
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
        let conn = c.key;
        self.signals
            .push(on_drop(dropped_rx, move |close| Signal::ConnDropped {
                conn,
                close,
            }));
        NodeConn::new(parts)
    }

    fn stream_handles(&mut self, s: NewStream) -> (NodeSend, NodeRecv) {
        let (conn, stream) = (s.conn, s.id);
        let (ended, ended_rx) = oneshot::channel();
        let (dropped, dropped_rx) = oneshot::channel();
        self.signals
            .push(on_drop(ended_rx, move |()| Signal::SendEnded {
                conn,
                stream,
            }));
        self.signals
            .push(on_drop(dropped_rx, move |()| Signal::RecvDropped {
                conn,
                stream,
            }));
        (
            NodeSend::new(conn, stream, self.cmd_tx.clone(), ended),
            NodeRecv::new(conn, stream, self.cmd_tx.clone(), dropped),
        )
    }
}
