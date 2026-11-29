//! One connection inside `Node`: the quinn-proto `Connection` and the handles' pending
//! requests on it (12-node.md, rules 2 and 17).

use super::cmd::{
    CLOSE_GENERIC, CLOSE_REFUSED, CallId, ConnKey, NewStream, Output, StreamOrigin, Value,
};
use bytes::Bytes;
use lattice_key::NodeId;
use lattice_transport::{CloseReason, PathInfo, PathKind, TransportError};
use quinn_proto::{
    Connection, ConnectionHandle, Dir, ReadError, ReadableError, StreamId, VarInt, WriteError,
};
use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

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
}

fn reply(out: &mut Vec<Output>, id: CallId, value: Value) {
    out.push(Output::Reply { id, value });
}

impl ConnState {
    pub(super) fn new(key: ConnKey, ch: ConnectionHandle, conn: Connection) -> Self {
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

    /// The path for the UI: direct only until M2.14(c).
    pub(super) fn path(&self) -> PathInfo {
        let rtt = self.quinn.as_ref().map_or(Duration::ZERO, |(_, c)| c.rtt());
        PathInfo::new(PathKind::Direct, rtt)
    }

    /// The largest datagram the connection sends now; 0 when it sends none.
    pub(super) fn datagram_max(&mut self) -> usize {
        self.quinn
            .as_mut()
            .and_then(|(_, c)| c.datagrams().max_size())
            .unwrap_or(0)
    }

    /// Publishes the path when the RTT moved by [`RTT_PUBLISH_STEP`] (rule 12).
    pub(super) fn publish_rtt(&mut self, out: &mut Vec<Output>) {
        if !self.established {
            return;
        }
        let path = self.path();
        let moved = self
            .rtt_shown
            .is_none_or(|was| was.abs_diff(path.rtt()) >= RTT_PUBLISH_STEP);
        if moved {
            self.rtt_shown = Some(path.rtt());
            out.push(Output::Publish {
                conn: self.key,
                path,
            });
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
    pub(super) fn fail(&mut self, err: TransportError, out: &mut Vec<Output>) {
        self.lost.get_or_insert(err.clone());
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

    fn give_stream(
        &mut self,
        id: CallId,
        sid: StreamId,
        origin: StreamOrigin,
        out: &mut Vec<Output>,
    ) {
        let state = StreamState {
            send_alive: true,
            recv_alive: true,
            ..StreamState::default()
        };
        self.streams.insert(sid, state);
        let s = NewStream {
            conn: self.key,
            id: sid,
            origin,
        };
        reply(out, id, Value::Stream(Ok(s)));
    }

    fn serve_opens(&mut self, out: &mut Vec<Output>) {
        while let Some(&id) = self.opens.front() {
            let Some((_, conn)) = &mut self.quinn else {
                return;
            };
            let Some(sid) = conn.streams().open(Dir::Bi) else {
                return;
            };
            self.opens.pop_front();
            self.give_stream(id, sid, StreamOrigin::Opened, out);
        }
    }

    fn serve_accepts(&mut self, out: &mut Vec<Output>) {
        while let Some(&id) = self.accepts.front() {
            let next = match self.accepted_back.pop_front() {
                Some(sid) => Some(sid),
                None => self
                    .quinn
                    .as_mut()
                    .and_then(|(_, c)| c.streams().accept(Dir::Bi)),
            };
            let Some(sid) = next else {
                return;
            };
            self.accepts.pop_front();
            self.give_stream(id, sid, StreamOrigin::Accepted, out);
        }
    }

    fn serve_datagrams(&mut self, out: &mut Vec<Output>) {
        while let Some(&id) = self.datagrams.front() {
            let Some(bytes) = self.quinn.as_mut().and_then(|(_, c)| c.datagrams().recv()) else {
                return;
            };
            self.datagrams.pop_front();
            reply(out, id, Value::Datagram(Ok(bytes)));
        }
    }

    fn serve_writes(&mut self, sid: StreamId, out: &mut Vec<Output>) {
        let (Some((_, conn)), Some(s)) = (&mut self.quinn, self.streams.get_mut(&sid)) else {
            return;
        };
        while let Some((id, bytes)) = s.writes.front_mut() {
            match conn.send_stream(sid).write(bytes) {
                Ok(n) if n >= bytes.len() => {
                    reply(out, *id, Value::Done(Ok(())));
                    s.writes.pop_front();
                }
                Ok(n) => {
                    let _sent = bytes.split_to(n);
                }
                Err(WriteError::Blocked) => return,
                Err(WriteError::Stopped(_) | WriteError::ClosedStream) => {
                    reply(out, *id, Value::Done(Err(TransportError::Closed)));
                    s.writes.pop_front();
                }
            }
        }
        if s.finish {
            s.finish = false;
            // A stream stopped or reset by the peer has nothing to finish.
            conn.send_stream(sid).finish().ok();
        }
    }

    fn serve_read(&mut self, sid: StreamId, out: &mut Vec<Output>) {
        let (Some((_, conn)), Some(s)) = (&mut self.quinn, self.streams.get_mut(&sid)) else {
            return;
        };
        let Some((id, max)) = s.read else {
            return;
        };
        let got = match conn.recv_stream(sid).read(true) {
            Ok(mut chunks) => match chunks.next(max) {
                Ok(Some(chunk)) => Ok(Some(chunk.bytes)),
                Ok(None) => Ok(None),
                Err(ReadError::Blocked) => return,
                Err(ReadError::Reset(_)) => Err(TransportError::Closed),
            },
            Err(ReadableError::ClosedStream | ReadableError::IllegalOrderedRead) => {
                Err(TransportError::Closed)
            }
        };
        s.read = None;
        reply(out, id, Value::Read(got));
    }
}
