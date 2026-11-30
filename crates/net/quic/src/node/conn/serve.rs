//! Answering the handles' requests from quinn-proto's state, and pushing reads within
//! each receive half's credit (12-node.md, rule 17).

use super::{ConnState, RecvSide, SendSide, StreamState, reply};
use crate::msg::{CallId, ConnKey, NewStream, READ_CHUNKS, ReadItem, Value};
use crate::node::Output;
use lattice_transport::TransportError;
use quinn_proto::{Dir, ReadError, StreamId, WriteError};

/// Largest chunk one pushed read carries (proposed).
const READ_MAX: usize = 64 * 1024;

impl StreamState {
    /// Both halves live, with a full channel's credit.
    fn new() -> Self {
        Self {
            send: SendSide::Open,
            recv: RecvSide::Open,
            credit: READ_CHUNKS,
            writes: std::collections::VecDeque::new(),
        }
    }

    /// Pushes one read; an end or error closes the receive side. A spent credit asks the
    /// loop for room (rule 17).
    pub(super) fn push(
        &mut self,
        conn: ConnKey,
        stream: StreamId,
        item: ReadItem,
        out: &mut Vec<Output>,
    ) {
        if !matches!(item, Ok(Some(_))) {
            self.recv = RecvSide::Ended;
        }
        self.credit = self.credit.saturating_sub(1);
        out.push(Output::Read { conn, stream, item });
        if self.credit == 0 && self.recv == RecvSide::Open {
            out.push(Output::ReadFull { conn, stream });
        }
    }
}

impl ConnState {
    fn give_stream(&mut self, id: CallId, sid: StreamId, out: &mut Vec<Output>) {
        self.streams.insert(sid, StreamState::new());
        // Bytes may wait already: a peer's first frame raises no readable event.
        self.readable.insert(sid);
        let s = NewStream {
            conn: self.key,
            id: sid,
        };
        reply(out, id, Value::Stream(Ok(s)));
    }

    pub(super) fn serve_opens(&mut self, out: &mut Vec<Output>) {
        while let Some(&id) = self.opens.front() {
            let Some((_, conn)) = &mut self.quinn else {
                return;
            };
            let Some(sid) = conn.streams().open(Dir::Bi) else {
                return;
            };
            self.opens.pop_front();
            self.give_stream(id, sid, out);
        }
    }

    pub(super) fn serve_accepts(&mut self, out: &mut Vec<Output>) {
        while let Some(&id) = self.accepts.front() {
            let next = self
                .quinn
                .as_mut()
                .and_then(|(_, c)| c.streams().accept(Dir::Bi));
            let Some(sid) = next else {
                return;
            };
            self.accepts.pop_front();
            self.give_stream(id, sid, out);
        }
    }

    pub(super) fn serve_datagrams(&mut self, out: &mut Vec<Output>) {
        while let Some(&id) = self.datagrams.front() {
            let Some(bytes) = self.quinn.as_mut().and_then(|(_, c)| c.datagrams().recv()) else {
                return;
            };
            self.datagrams.pop_front();
            reply(out, id, Value::Datagram(Ok(bytes)));
        }
    }

    pub(super) fn serve_writes(&mut self, sid: StreamId, out: &mut Vec<Output>) {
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
        if s.send == SendSide::Finishing {
            s.send = SendSide::Done;
            // A stream stopped or reset by the peer has nothing to finish.
            conn.send_stream(sid).finish().ok();
        }
    }

    /// Pushes what quinn-proto holds for `sid`, while the receive half has credit. With
    /// no credit nothing is read, so QUIC flow control holds the peer back; `ReadRoom`
    /// marks the stream readable again (rule 17).
    pub(super) fn serve_read(&mut self, sid: StreamId, out: &mut Vec<Output>) {
        let key = self.key;
        let (Some((_, conn)), Some(s)) = (&mut self.quinn, self.streams.get_mut(&sid)) else {
            return;
        };
        if s.recv != RecvSide::Open || s.credit == 0 {
            return;
        }
        let mut recv = conn.recv_stream(sid);
        let Ok(mut chunks) = recv.read(true) else {
            return s.push(key, sid, Err(TransportError::Closed), out);
        };
        while s.recv == RecvSide::Open && s.credit > 0 {
            let item = match chunks.next(READ_MAX) {
                Ok(Some(chunk)) => Ok(Some(chunk.bytes)),
                Ok(None) => Ok(None),
                Err(ReadError::Blocked) => break,
                Err(ReadError::Reset(_)) => Err(TransportError::Closed),
            };
            s.push(key, sid, item, out);
        }
        // Gives the read bytes back to flow control; the loop pulls the update.
        let _transmit = chunks.finalize();
    }
}
