//! Answering the handles' requests from quinn-proto's state (12-node.md, rule 17).

use super::{ConnState, StreamState, reply};
use crate::node::cmd::{CallId, NewStream, Output, StreamOrigin, Value};
use lattice_transport::TransportError;
use quinn_proto::{Dir, ReadError, ReadableError, StreamId, WriteError};

impl ConnState {
    pub(super) fn give_stream(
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

    pub(super) fn serve_opens(&mut self, out: &mut Vec<Output>) {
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

    pub(super) fn serve_accepts(&mut self, out: &mut Vec<Output>) {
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
        if s.finish {
            s.finish = false;
            // A stream stopped or reset by the peer has nothing to finish.
            conn.send_stream(sid).finish().ok();
        }
    }

    pub(super) fn serve_read(&mut self, sid: StreamId, out: &mut Vec<Output>) {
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
