//! One connection inside `Node`: the quinn-proto `Connection` and the handles' pending
//! requests on it (12-node.md, rules 2 and 17).

use super::input::{CLOSE_GENERIC, CLOSE_IDENTITY, CLOSE_REFUSED, Output};
use crate::msg::{CallId, ConnKey, SendEnd, Shown, Value};
use bytes::Bytes;
use lattice_key::NodeId;
use lattice_link::PeerAddr;
use lattice_transport::{CloseReason, LinkStatus, PathInfo, PathKind, TransportError};
use quinn_proto::{Connection, ConnectionHandle, StreamId, VarInt};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::{Duration, Instant};

mod serve;

/// Error code of a stream stop or reset by `Node` (a dropped reader or writer).
const STREAM_DROPPED: VarInt = VarInt::from_u32(0);

/// The send side of a stream (rule 18).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SendSide {
    /// The send half is live.
    Open,
    /// `finish` came: finish once the queued writes are taken.
    Finishing,
    /// Finished or reset.
    Done,
}

/// The receive side of a stream (rule 17).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RecvSide {
    /// The receive half is live, and reads are still pushed.
    Open,
    /// The end or the error was pushed; the receive half is live.
    Ended,
    /// The receive half dropped.
    Dropped,
}

/// The handles' state of one bi stream.
#[derive(Debug)]
struct StreamState {
    send: SendSide,
    recv: RecvSide,
    /// Chunks the receive half's channel takes before it is full (rule 17).
    credit: usize,
    /// Writes not yet taken by quinn-proto, oldest first, with the bytes left.
    writes: VecDeque<(CallId, Bytes)>,
}

/// One connection and the requests waiting on it.
pub(super) struct ConnState {
    pub(super) key: ConnKey,
    /// `None` once quinn-proto drained it.
    pub(super) quinn: Option<(ConnectionHandle, Connection)>,
    /// The dialed id, or the verified id once an accepted handshake ends.
    pub(super) peer: Option<NodeId>,
    /// Dial commands waiting for the handshake.
    pub(super) dialers: Vec<CallId>,
    pub(super) dialed: bool,
    pub(super) established: bool,
    /// Why it ended; every later request fails with it.
    pub(super) lost: Option<TransportError>,
    /// Live connection handles: replies given minus drops (rule 20).
    pub(super) handles: u32,
    opens: VecDeque<CallId>,
    accepts: VecDeque<CallId>,
    datagrams: VecDeque<CallId>,
    streams: BTreeMap<StreamId, StreamState>,
    /// Streams quinn-proto may have bytes for, or whose credit came back: served next.
    readable: BTreeSet<StreamId>,
    /// The peer's health and current path RTT from the link's last `Status`, from pings
    /// (rule 12; 13-path-control.md, rule 16).
    pub(super) healthy: bool,
    pub(super) rtt: Duration,
    /// When the last QUIC datagram for it came: the idle timer runs from there (Busy peer).
    pub(super) last_rx: Option<Instant>,
    /// The link's current path to the peer (15-link.md, rule 15).
    pub(super) kind: PathKind,
    /// The link peer: the remote address quinn-proto sees.
    pub(super) peer_addr: Option<PeerAddr>,
    /// The link holds `peer_addr` for it (16-link-handshake.md, rule 33).
    pub(super) linked: bool,
    /// When its first packet came or went: an inbound handshake ends at this plus
    /// `HANDSHAKE_DEADLINE` (12-node.md, rule 25).
    pub(super) born: Instant,
}

fn reply(out: &mut Vec<Output>, id: CallId, value: Value) {
    out.push(Output::Reply { id, value });
}

impl ConnState {
    pub(super) fn new(
        key: ConnKey,
        ch: ConnectionHandle,
        conn: Connection,
        peer_addr: Option<PeerAddr>,
        born: Instant,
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
            datagrams: VecDeque::new(),
            streams: BTreeMap::new(),
            readable: BTreeSet::new(),
            healthy: true,
            rtt: Duration::ZERO,
            last_rx: None,
            kind: PathKind::Relay,
            peer_addr,
            linked: false,
            born,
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

    /// One connection handle is gone (rule 20).
    pub(super) fn release_handle(&mut self) {
        match self.handles.checked_sub(1) {
            Some(n) => self.handles = n,
            None => tracing::error!(key = ?self.key, "handle released twice"),
        }
    }

    /// Streams with a live half or queued writes.
    #[cfg(test)]
    pub(super) fn stream_count(&self) -> usize {
        self.streams.len()
    }

    /// No handle and no stream half is live (rule 20).
    pub(super) fn unheld(&self) -> bool {
        self.handles == 0 && self.streams.is_empty()
    }

    /// The path for the UI: its RTT from pings, never quinn-proto's (rule 12).
    pub(super) fn path(&self) -> PathInfo {
        PathInfo::new(self.kind, self.rtt)
    }

    /// The largest datagram the connection sends now; 0 when it sends none.
    pub(super) fn datagram_max(&mut self) -> usize {
        self.quinn
            .as_mut()
            .and_then(|(_, c)| c.datagrams().max_size())
            .unwrap_or(0)
    }

    /// The link's status of the peer: at establishment and on each `Status` (rule 12).
    pub(super) fn seed_link(&mut self, status: &LinkStatus) {
        self.kind = status.path().kind();
        self.healthy = status.healthy();
        self.rtt = status.path().rtt();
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

    /// The instant an inbound handshake still running ends (12-node.md, rule 25).
    pub(super) fn handshake_deadline(&self, limit: Duration) -> Option<Instant> {
        let pending = !self.dialed && !self.established && self.lost.is_none();
        (pending && self.quinn.is_some()).then(|| self.born + limit)
    }

    /// Closes an inbound connection whose TLS key is not its link peer's (15-link.md,
    /// rule 16): no `accept` gets it.
    pub(super) fn refuse_identity(&mut self, now: Instant, out: &mut Vec<Output>) {
        if let Ok(conn) = self.live() {
            conn.close(now, CLOSE_IDENTITY, Bytes::from_static(b"identity"));
        }
        self.fail(TransportError::IdentityMismatch, out);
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
        for (&sid, s) in &mut self.streams {
            if s.recv == RecvSide::Open && s.credit > 0 {
                // A full channel gets the error once its reader makes room.
                s.push(self.key, sid, Err(err.clone()), out);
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
            Some(s) if s.send == SendSide::Open => s.writes.push_back((id, bytes)),
            _ => reply(out, id, Value::Done(Err(TransportError::Closed))),
        }
        self.serve(out);
    }

    /// The receive half's channel has `room` free slots again (rule 17).
    pub(super) fn read_room(&mut self, sid: StreamId, room: usize, out: &mut Vec<Output>) {
        if let Some(s) = self.streams.get_mut(&sid) {
            s.credit = room;
            self.readable.insert(sid);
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

    /// quinn-proto has news for the receive side of `sid` (rule 17).
    pub(super) fn mark_readable(&mut self, sid: StreamId) {
        self.readable.insert(sid);
    }

    /// The send half ended: `finish` finishes after the queued writes; a drop drops them
    /// and resets the stream (rule 18).
    pub(super) fn send_ended(&mut self, sid: StreamId, end: SendEnd, out: &mut Vec<Output>) {
        let Some(s) = self.streams.get_mut(&sid) else {
            return;
        };
        match end {
            SendEnd::Finish => s.send = SendSide::Finishing,
            SendEnd::Reset => {
                s.send = SendSide::Done;
                for (id, _) in s.writes.drain(..) {
                    reply(out, id, Value::Done(Err(TransportError::Closed)));
                }
                if let Ok(conn) = self.live() {
                    // A stream that ended already has nothing to reset.
                    conn.send_stream(sid).reset(STREAM_DROPPED).ok();
                }
            }
        }
        self.serve(out);
    }

    /// The receive half dropped: stop the stream, unless it ended. Bytes not pushed yet
    /// are dropped with it.
    pub(super) fn recv_dropped(&mut self, sid: StreamId) {
        let Some(s) = self.streams.get_mut(&sid) else {
            return;
        };
        s.recv = RecvSide::Dropped;
        if let Ok(conn) = self.live() {
            // A stream that ended already has nothing to stop.
            conn.recv_stream(sid).stop(STREAM_DROPPED).ok();
        }
        self.forget_stream(sid);
    }

    fn forget_stream(&mut self, sid: StreamId) {
        if self.streams.get(&sid).is_some_and(|s| {
            s.send != SendSide::Open && s.recv == RecvSide::Dropped && s.writes.is_empty()
        }) {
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
        for sid in std::mem::take(&mut self.readable) {
            self.serve_read(sid, out);
        }
        let sids: Vec<StreamId> = self.streams.keys().copied().collect();
        for sid in sids {
            self.serve_writes(sid, out);
            self.forget_stream(sid);
        }
    }
}
