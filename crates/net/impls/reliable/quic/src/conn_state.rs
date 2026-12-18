use crate::command::{ConnKey, ConnTicket, Reply, StreamKey};
use bytes::Bytes;
use lattice_link_contract::NodeId;
use lattice_reliable_contract::ReliableError;
use quinn_proto::{Connection, ConnectionHandle, Dir, ReadError, StreamId, WriteError};
use std::collections::{BTreeMap, VecDeque};
use std::time::Instant;

pub(crate) struct WriteRequest {
    pub(crate) bytes: Bytes,
    pub(crate) reply: Reply<()>,
}

pub(crate) struct ReadRequest {
    pub(crate) len: usize,
    pub(crate) reply: Reply<Option<Bytes>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SendSide {
    Open,
    Finishing,
    Done,
    Reset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RecvSide {
    Open,
    Eof,
    Failed,
}

/// State of one bidirectional stream inside the owner core.
pub(crate) struct StreamState {
    pub(crate) writes: VecDeque<WriteRequest>,
    pub(crate) reads: VecDeque<ReadRequest>,
    pub(crate) readable: bool,
    pub(crate) send: SendSide,
    pub(crate) recv: RecvSide,
}

impl StreamState {
    fn new() -> Self {
        Self {
            writes: VecDeque::new(),
            reads: VecDeque::new(),
            readable: true,
            send: SendSide::Open,
            recv: RecvSide::Open,
        }
    }
}

/// State of one QUIC connection inside the owner core.
pub(crate) struct ConnState {
    pub(crate) key: ConnKey,
    pub(crate) quinn: Option<(ConnectionHandle, Connection)>,
    pub(crate) attributed: NodeId,
    pub(crate) peer: Option<NodeId>,
    pub(crate) dialed: bool,
    /// An RL-15 re-dial attempt rather than a dial a connect started.
    pub(crate) redialed: bool,
    pub(crate) established: bool,
    pub(crate) ready: bool,
    pub(crate) lost: Option<ReliableError>,
    pub(crate) born: Instant,
    pub(crate) dialers: Vec<Reply<ConnTicket>>,
    pub(crate) opens: VecDeque<Reply<StreamKey>>,
    pub(crate) accepts: VecDeque<Reply<StreamKey>>,
    pub(crate) streams: BTreeMap<StreamId, StreamState>,
}

impl ConnState {
    pub(crate) fn new(
        key: ConnKey,
        handle: ConnectionHandle,
        conn: Connection,
        attributed: NodeId,
        dialed: bool,
        born: Instant,
    ) -> Self {
        Self {
            key,
            quinn: Some((handle, conn)),
            attributed,
            peer: None,
            dialed,
            redialed: false,
            established: false,
            ready: false,
            lost: None,
            born,
            dialers: Vec::new(),
            opens: VecDeque::new(),
            accepts: VecDeque::new(),
            streams: BTreeMap::new(),
        }
    }

    pub(crate) fn live_error(&self) -> Option<ReliableError> {
        self.lost.clone()
    }

    pub(crate) fn fail(&mut self, error: ReliableError) {
        if self.lost.is_none() {
            self.lost = Some(error.clone());
        }
        let error = self.lost.clone().unwrap_or(ReliableError::Closed);
        for reply in self.dialers.drain(..) {
            let _unused = reply.send(Err(error.clone()));
        }
        for reply in self.opens.drain(..).chain(self.accepts.drain(..)) {
            let _unused = reply.send(Err(error.clone()));
        }
        for stream in self.streams.values_mut() {
            for write in stream.writes.drain(..) {
                let _unused = write.reply.send(Err(error.clone()));
            }
            for read in stream.reads.drain(..) {
                let _unused = read.reply.send(Err(error.clone()));
            }
        }
        self.streams.clear();
    }

    fn give_stream(&mut self, id: StreamId, reply: Reply<StreamKey>) {
        self.streams.insert(id, StreamState::new());
        let _unused = reply.send(Ok(StreamKey { conn: self.key, id }));
    }

    pub(crate) fn open_bi(&mut self, reply: Reply<StreamKey>) {
        if let Some(error) = self.live_error() {
            let _unused = reply.send(Err(error));
            return;
        }
        self.opens.push_back(reply);
        self.serve_open_bi();
    }

    pub(crate) fn accept_bi(&mut self, reply: Reply<StreamKey>) {
        if let Some(error) = self.live_error() {
            let _unused = reply.send(Err(error));
            return;
        }
        self.accepts.push_back(reply);
        self.serve_accept_bi();
    }

    pub(crate) fn serve_open_bi(&mut self) {
        while let Some(reply) = self.opens.pop_front() {
            let Some((_, conn)) = &mut self.quinn else {
                let _unused = reply.send(Err(ReliableError::Closed));
                continue;
            };
            let Some(id) = conn.streams().open(Dir::Bi) else {
                self.opens.push_front(reply);
                return;
            };
            self.give_stream(id, reply);
        }
    }

    pub(crate) fn serve_accept_bi(&mut self) {
        while let Some(reply) = self.accepts.pop_front() {
            let Some((_, conn)) = &mut self.quinn else {
                let _unused = reply.send(Err(ReliableError::Closed));
                continue;
            };
            let Some(id) = conn.streams().accept(Dir::Bi) else {
                self.accepts.push_front(reply);
                return;
            };
            self.give_stream(id, reply);
        }
    }

    pub(crate) fn write(&mut self, id: StreamId, bytes: Bytes, reply: Reply<()>) {
        let Some(stream) = self.streams.get_mut(&id) else {
            let _unused = reply.send(Err(ReliableError::Closed));
            return;
        };
        if stream.send != SendSide::Open {
            let _unused = reply.send(Err(ReliableError::Closed));
            return;
        }
        stream.writes.push_back(WriteRequest { bytes, reply });
        self.serve_write(id);
    }

    pub(crate) fn read(&mut self, id: StreamId, len: usize, reply: Reply<Option<Bytes>>) {
        let Some(stream) = self.streams.get_mut(&id) else {
            let _unused = reply.send(Err(ReliableError::Closed));
            return;
        };
        match stream.recv {
            RecvSide::Open => stream.reads.push_back(ReadRequest { len, reply }),
            RecvSide::Eof => {
                let _unused = reply.send(Ok(None));
            }
            RecvSide::Failed => {
                let _unused = reply.send(Err(ReliableError::Closed));
            }
        }
        self.serve_read(id);
    }

    pub(crate) fn finish(&mut self, id: StreamId) {
        if let Some(stream) = self.streams.get_mut(&id)
            && stream.send == SendSide::Open
        {
            stream.send = SendSide::Finishing;
        }
        self.serve_write(id);
    }

    pub(crate) fn reset(&mut self, id: StreamId) {
        let mut requests = Vec::new();
        let Some(stream) = self.streams.get_mut(&id) else {
            return;
        };
        if stream.send != SendSide::Open && stream.send != SendSide::Finishing {
            return;
        }
        stream.send = SendSide::Reset;
        requests.extend(stream.writes.drain(..));
        if let Some((_, conn)) = &mut self.quinn {
            let _unused = conn.send_stream(id).reset(quinn_proto::VarInt::from_u32(0));
        }
        for request in requests {
            let _unused = request.reply.send(Err(ReliableError::Closed));
        }
        self.remove_stream_if_done(id);
    }

    pub(crate) fn serve_write(&mut self, id: StreamId) {
        loop {
            let Some(mut request) = self
                .streams
                .get_mut(&id)
                .and_then(|stream| stream.writes.pop_front())
            else {
                break;
            };
            let Some((_, conn)) = &mut self.quinn else {
                let _unused = request.reply.send(Err(ReliableError::Closed));
                continue;
            };
            match conn.send_stream(id).write(&request.bytes) {
                Ok(n) if n >= request.bytes.len() => {
                    let _unused = request.reply.send(Ok(()));
                }
                Ok(n) => {
                    request.bytes = request.bytes.slice(n..);
                    if let Some(stream) = self.streams.get_mut(&id) {
                        stream.writes.push_front(request);
                    }
                    return;
                }
                Err(WriteError::Blocked) => {
                    if let Some(stream) = self.streams.get_mut(&id) {
                        stream.writes.push_front(request);
                    }
                    return;
                }
                Err(WriteError::Stopped(_) | WriteError::ClosedStream) => {
                    let _unused = request.reply.send(Err(ReliableError::Closed));
                }
            }
        }
        let finishing = self
            .streams
            .get(&id)
            .is_some_and(|stream| stream.send == SendSide::Finishing);
        if finishing
            && let Some((_, conn)) = &mut self.quinn
            && conn.send_stream(id).finish().is_ok()
            && let Some(stream) = self.streams.get_mut(&id)
        {
            stream.send = SendSide::Done;
        }
        self.remove_stream_if_done(id);
    }

    pub(crate) fn serve_read(&mut self, id: StreamId) {
        while self.serve_read_once(id) {}
    }

    fn serve_read_once(&mut self, id: StreamId) -> bool {
        if !self.read_ready(id) {
            return false;
        }
        let len = self.read_len(id);
        let Some(outcome) = self.read_chunk(id, len) else {
            return false;
        };
        self.complete_read(id, outcome);
        true
    }

    fn read_ready(&self, id: StreamId) -> bool {
        self.streams
            .get(&id)
            .is_some_and(|stream| stream.readable && !stream.reads.is_empty())
    }

    fn read_len(&self, id: StreamId) -> usize {
        self.streams
            .get(&id)
            .and_then(|stream| stream.reads.front())
            .map_or(0, |request| request.len)
    }

    fn read_chunk(
        &mut self,
        id: StreamId,
        len: usize,
    ) -> Option<Result<Option<Bytes>, ReliableError>> {
        let Some((_, conn)) = &mut self.quinn else {
            return None;
        };
        let mut reader = conn.recv_stream(id);
        let Ok(mut chunks) = reader.read(true) else {
            self.fail_read(id, ReliableError::Closed);
            return None;
        };
        let outcome = match chunks.next(len) {
            Ok(Some(chunk)) => Some(Ok(Some(chunk.bytes))),
            Ok(None) => Some(Ok(None)),
            Err(ReadError::Blocked) => {
                if let Some(stream) = self.streams.get_mut(&id) {
                    stream.readable = false;
                }
                None
            }
            Err(ReadError::Reset(_)) => Some(Err(ReliableError::Closed)),
        };
        let _transmit = chunks.finalize();
        outcome
    }

    fn complete_read(&mut self, id: StreamId, outcome: Result<Option<Bytes>, ReliableError>) {
        let Some(request) = self
            .streams
            .get_mut(&id)
            .and_then(|stream| stream.reads.pop_front())
        else {
            return;
        };
        let outcome_is_eof = outcome.as_ref().is_ok_and(Option::is_none);
        let terminal = outcome_is_eof || outcome.is_err();
        let _unused = request.reply.send(outcome);
        if terminal {
            let recv = if outcome_is_eof {
                RecvSide::Eof
            } else {
                RecvSide::Failed
            };
            if let Some(stream) = self.streams.get_mut(&id) {
                stream.recv = recv;
            }
            self.clear_reads(id);
            self.remove_stream_if_done(id);
        }
    }

    fn fail_read(&mut self, id: StreamId, error: ReliableError) {
        if let Some(stream) = self.streams.get_mut(&id)
            && let Some(request) = stream.reads.pop_front()
        {
            let _unused = request.reply.send(Err(error));
        }
        if let Some(stream) = self.streams.get_mut(&id) {
            stream.recv = RecvSide::Failed;
        }
        self.clear_reads(id);
        self.remove_stream_if_done(id);
    }

    fn remove_stream_if_done(&mut self, id: StreamId) {
        let done = self.streams.get(&id).is_some_and(|stream| {
            stream.recv != RecvSide::Open
                && matches!(stream.send, SendSide::Done | SendSide::Reset)
                && stream.writes.is_empty()
                && stream.reads.is_empty()
        });
        if done {
            self.streams.remove(&id);
        }
    }

    fn clear_reads(&mut self, id: StreamId) {
        if let Some(stream) = self.streams.get_mut(&id) {
            for request in stream.reads.drain(..) {
                let _unused = request.reply.send(Err(ReliableError::Closed));
            }
        }
    }
}
