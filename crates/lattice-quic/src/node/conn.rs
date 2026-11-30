//! One connection inside `Node`: the quinn-proto `Connection` and the handles' pending
//! requests on it (12-node.md, rules 2 and 17).

use super::cmd::{
    CLOSE_GENERIC, CLOSE_REFUSED, CallId, ConnKey, NewStream, Output, Shown, StreamOrigin, Value,
};
use bytes::Bytes;
use lattice_key::NodeId;
use lattice_transport::{CloseReason, LinkStatus, PathInfo, PathKind, TransportError};
use quinn_proto::{Connection, ConnectionHandle, StreamId, VarInt};
use std::collections::{BTreeMap, VecDeque};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

mod serve;

/// Error code of a stream reset or stop by `Node` (an unclaimed open, a dropped reader).
const STREAM_DROPPED: VarInt = VarInt::from_u32(0);

/// An RTT move this large publishes the path again (12-node.md, rule 12).
const RTT_PUBLISH_STEP: Duration = Duration::from_millis(1);

/// The handles' state of one bi stream.
#[derive(Debug, Default)]
struct StreamState {
    /// The one outstanding read (rule 17) and its byte limit.
    read: Option<(CallId, usize)>,
    /// Writes not yet taken by quinn-proto, oldest first, with the bytes left.
    writes: VecDeque<(CallId, Bytes)>,
    /// The send half ended: finish once `writes` is empty.
    finish: bool,
    send_alive: bool,
    recv_alive: bool,
}

/// One connection and the requests waiting on it.
pub(super) struct ConnState {
    pub(super) key: ConnKey,
    /// `None` once quinn-proto drained it.
    pub(super) quinn: Option<(ConnectionHandle, Connection)>,
    /// The dialed id, or the verified id once an accepted handshake ends.
    pub(super) peer: Option<NodeId>,
    /// Dial commands waiting for the handshake, the first one fresh (rule 17).
    pub(super) dialers: Vec<CallId>,
    pub(super) dialed: bool,
    pub(super) established: bool,
    /// Why it ended; every later request fails with it.
    pub(super) lost: Option<TransportError>,
    /// Live connection handles: replies given minus drops and unclaimed replies (rule 20).
    pub(super) handles: u32,
    opens: VecDeque<CallId>,
    accepts: VecDeque<CallId>,
    /// Accepted streams whose reply was unclaimed: served first (rule 17).
    accepted_back: VecDeque<StreamId>,
    datagrams: VecDeque<CallId>,
    streams: BTreeMap<StreamId, StreamState>,
    rtt_shown: Option<Duration>,
    /// The peer's health from `NetCore`'s last `Status`; a direct connection stays healthy
    /// (rule 12; 10-netcore.md › Contract).
    pub(super) healthy: bool,
    /// Relay for a peer's virtual address, else direct (01-transport.md, Paths rule 8).
    pub(super) kind: PathKind,
    /// The extra registration this dial took one use of; given back once it ends
    /// (01-transport.md, Connect sequence step 7).
    pub(super) held: Option<SocketAddr>,
}

fn reply(out: &mut Vec<Output>, id: CallId, value: Value) {
    out.push(Output::Reply { id, value });
}

impl ConnState {
    pub(super) fn new(
        key: ConnKey,
        ch: ConnectionHandle,
        conn: Connection,
        kind: PathKind,
    ) -> Self {
        Self {
            key,
            quinn: Some((ch, conn)),
            peer: None,
            dialers: Vec::new(),
            dialed: false,
            established: false,
            lost: None,
            handles: 0,
            opens: VecDeque::new(),
            accepts: VecDeque::new(),
            accepted_back: VecDeque::new(),
            datagrams: VecDeque::new(),
            streams: BTreeMap::new(),
            rtt_shown: None,
            healthy: true,
            kind,
            held: None,
        }
    }

    /// The connection while requests may use it.
    fn live(&mut self) -> Result<&mut Connection, TransportError> {
        if let Some(e) = &self.lost {
            return Err(e.clone());
        }
        match &mut self.quinn {
            Some((_, c)) => Ok(c),
            None => Err(TransportError::Closed),
        }
    }

    /// One connection handle is gone: a drop or an unclaimed reply (rule 20).
    pub(super) fn release_handle(&mut self) {
        match self.handles.checked_sub(1) {
            Some(n) => self.handles = n,
            None => tracing::error!(key = ?self.key, "handle released twice"),
        }
    }

    /// No handle and no stream half is live (rule 20).
    pub(super) fn unheld(&self) -> bool {
        self.handles == 0 && self.streams.is_empty()
    }

    /// The path for the UI.
    pub(super) fn path(&self) -> PathInfo {
        let rtt = self.quinn.as_ref().map_or(Duration::ZERO, |(_, c)| c.rtt());
        PathInfo::new(self.kind, rtt)
    }

    /// The largest datagram the connection sends now; 0 when it sends none.
    pub(super) fn datagram_max(&mut self) -> usize {
        self.quinn
            .as_mut()
            .and_then(|(_, c)| c.datagrams().max_size())
            .unwrap_or(0)
    }

    /// At establishment a relay connection takes its peer's health from `NetCore` now; a
    /// direct one stays healthy (rule 12).
    pub(super) fn seed_health(&mut self, healthy: bool) {
        if self.kind == PathKind::Relay {
            self.healthy = healthy;
        }
    }

    /// The link for the UI: path, RTT and health (rule 12).
    pub(super) fn link(&self) -> LinkStatus {
        LinkStatus::new(self.path(), self.healthy)
    }

    /// Publishes the status: the link, and the end once it ended (rule 12).
    pub(super) fn publish(&self, out: &mut Vec<Output>) {
        let shown = Shown {
            link: self.link(),
            ended: self.lost.clone(),
        };
        out.push(Output::Publish {
            conn: self.key,
            shown,
        });
    }

    /// Publishes the status when the RTT moved by [`RTT_PUBLISH_STEP`] (rule 12).
    pub(super) fn publish_rtt(&mut self, out: &mut Vec<Output>) {
        if !self.established {
            return;
        }
        let rtt = self.path().rtt();
        let moved = self
            .rtt_shown
            .is_none_or(|was| was.abs_diff(rtt) >= RTT_PUBLISH_STEP);
        if moved {
            self.rtt_shown = Some(rtt);
            self.publish(out);
        }
    }

    /// Closes it with `reason`'s code, unless already closed, and fails every request.
    pub(super) fn close(&mut self, now: Instant, reason: CloseReason, out: &mut Vec<Output>) {
        let Ok(conn) = self.live() else {
            return;
        };
        let (code, why): (_, &[u8]) = match reason {
            CloseReason::Refused => (CLOSE_REFUSED, b"refused"),
            CloseReason::Done => (CLOSE_GENERIC, b"done"),
        };
        conn.close(now, code, Bytes::from_static(why));
        self.fail(TransportError::Closed, out);
    }

    /// The connection ended: every waiting request fails with `err`.
    /// The first end is published (rule 12).
    pub(super) fn fail(&mut self, err: TransportError, out: &mut Vec<Output>) {
        if self.lost.is_none() {
            self.lost = Some(err.clone());
            self.publish(out);
        }
        for id in self.dialers.drain(..) {
            reply(out, id, Value::Conn(Err(err.clone())));
        }
        let ids = self.opens.drain(..).chain(self.accepts.drain(..));
        for id in ids.collect::<Vec<_>>() {
            reply(out, id, Value::Stream(Err(err.clone())));
        }
        for id in self.datagrams.drain(..) {
            reply(out, id, Value::Datagram(Err(err.clone())));
        }
        for s in self.streams.values_mut() {
            if let Some((id, _)) = s.read.take() {
                reply(out, id, Value::Read(Err(err.clone())));
            }
            for (id, _) in s.writes.drain(..) {
                reply(out, id, Value::Done(Err(err.clone())));
            }
        }
    }

    pub(super) fn open_bi(&mut self, id: CallId, out: &mut Vec<Output>) {
        self.opens.push_back(id);
        self.serve(out);
    }

    pub(super) fn accept_bi(&mut self, id: CallId, out: &mut Vec<Output>) {
        self.accepts.push_back(id);
        self.serve(out);
    }

    pub(super) fn write(&mut self, id: CallId, sid: StreamId, bytes: Bytes, out: &mut Vec<Output>) {
        match self.streams.get_mut(&sid) {
            Some(s) if s.send_alive && !s.finish => s.writes.push_back((id, bytes)),
            _ => reply(out, id, Value::Done(Err(TransportError::Closed))),
        }
        self.serve(out);
    }

    pub(super) fn read(&mut self, id: CallId, sid: StreamId, max: usize, out: &mut Vec<Output>) {
        match self.streams.get_mut(&sid) {
            Some(s) if s.recv_alive && s.read.is_none() => s.read = Some((id, max)),
            _ => reply(out, id, Value::Read(Err(TransportError::Closed))),
        }
        self.serve(out);
    }

    /// A datagram send is fire and forget: any failure is loss (rule 19).
    pub(super) fn send_datagram(&mut self, bytes: Bytes) {
        if let Ok(conn) = self.live()
            && let Err(e) = conn.datagrams().send(bytes, true)
        {
            tracing::debug!(%e, "datagram dropped");
        }
    }

    pub(super) fn recv_datagram(&mut self, id: CallId, out: &mut Vec<Output>) {
        self.datagrams.push_back(id);
        self.serve(out);
    }

    /// The send half ended (finish or drop): finish after the queued writes.
    pub(super) fn send_ended(&mut self, sid: StreamId, out: &mut Vec<Output>) {
        if let Some(s) = self.streams.get_mut(&sid) {
            s.finish = true;
            s.send_alive = false;
        }
        self.serve(out);
    }

    /// The receive half dropped: answer its read, stop the stream, unless it ended.
    pub(super) fn recv_dropped(&mut self, sid: StreamId, out: &mut Vec<Output>) {
        let Some(s) = self.streams.get_mut(&sid) else {
            return;
        };
        s.recv_alive = false;
        if let Some((id, _)) = s.read.take() {
            // Every request gets a reply: the owner forgets its reply sender only then.
            reply(out, id, Value::Read(Err(TransportError::Closed)));
        }
        if let Ok(conn) = self.live() {
            // A stream that ended already has nothing to stop.
            conn.recv_stream(sid).stop(STREAM_DROPPED).ok();
        }
        self.forget_stream(sid);
    }

    /// An unclaimed stream reply (rule 17): an opened one is reset, an accepted one waits
    /// for the next `accept_bi`.
    pub(super) fn unclaimed_stream(&mut self, s: NewStream, out: &mut Vec<Output>) {
        self.streams.remove(&s.id);
        match s.origin {
            StreamOrigin::Accepted => {
                self.accepted_back.push_front(s.id);
                self.serve(out);
            }
            StreamOrigin::Opened => {
                if let Ok(conn) = self.live() {
                    // Either half may have ended already; nothing is left to reset then.
                    conn.send_stream(s.id).reset(STREAM_DROPPED).ok();
                    conn.recv_stream(s.id).stop(STREAM_DROPPED).ok();
                }
            }
        }
    }

    fn forget_stream(&mut self, sid: StreamId) {
        if self
            .streams
            .get(&sid)
            .is_some_and(|s| !s.send_alive && !s.recv_alive && s.writes.is_empty())
        {
            self.streams.remove(&sid);
        }
    }

    /// Answers every request quinn-proto can answer now.
    pub(super) fn serve(&mut self, out: &mut Vec<Output>) {
        if let Some(err) = self.lost.clone() {
            self.fail(err, out);
            return;
        }
        if !self.established {
            return;
        }
        self.serve_opens(out);
        self.serve_accepts(out);
        self.serve_datagrams(out);
        let sids: Vec<StreamId> = self.streams.keys().copied().collect();
        for sid in sids {
            self.serve_writes(sid, out);
            self.serve_read(sid, out);
            self.forget_stream(sid);
        }
    }
}
