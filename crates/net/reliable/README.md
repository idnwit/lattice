# `lattice-reliable-contract`

Reliable stream transport contract over authenticated peer links. Contains no QUIC or link implementation.

## Responsibilities

- Connect/accept contract: `ReliableTransport` opens or reuses the one connection to a peer and accepts inbound connections.
- Connection contract: `ReliableConn` opens and accepts bidirectional streams and closes with a `CloseReason`.
- Stream halves: `ReliableSendStream` and `ReliableRecvStream` with flow-controlled writes, graceful finish, write-side reset, and end-of-stream reads.
- Close and failure types: `CloseReason`, `ReliableError`.

## Not responsible for

- No implementation: no QUIC, no congestion control, no cryptography, no sockets.
- No runtime: all operations are futures the caller's executor drives; the contract picks no executor.
- No peer-link management; the authenticated datagram plane lives in `lattice-link-contract`.
- No unreliable datagrams on reliable connections; streams only.
- No stream prioritization; the contract exposes no scheduling hints.

## Design

The contract is async and peer-keyed. `ReliableTransport` is the entry point: `connect` opens or reuses the single connection per peer, `accept` yields `(NodeId, conn)` pairs, and `network_changed` propagates OS network changes so implementations can migrate paths. Connecting to `local_id` fails immediately with `Refused` without network traffic. Once `shutdown` begins, pending connect and accept operations fail `Closed`.

A `ReliableConn` multiplexes bidirectional streams. `open_bi` and `accept_bi` each return a send/recv pair.

Data flow: bytes written with `write_all` are flow-controlled; `finish` ends a stream cleanly; `reset` tears down the write side immediately, dropping unsent bytes; reads return `Ok(None)` at end of stream.

Invariants:

- One connection per peer: `connect` reuses rather than duplicates.
- `ReliableError` never carries secret peer bytes.
- Every error variant exposes a stable machine-readable `code()` string; the strings are API.
- Peer identity is verified: `remote_id` is the authenticated `NodeId`; handshake authentication failure surfaces as `Auth`.

## Interface

| Need | Use |
|---|---|
| Open/accept peer connections | `ReliableTransport` (`connect`, `accept`, `shutdown`, `network_changed`) |
| Multiplex streams, close | `ReliableConn` (`open_bi`, `accept_bi`, `close`) |
| Write/read stream halves | `ReliableSendStream` (`write_all`, `finish`, `reset`), `ReliableRecvStream` |
| Close reason, failures | `CloseReason`, `ReliableError` (stable `code()` strings) |

A minimal mock implementation shows the implementor-facing shape, including associated types and future-returning methods. It completes immediately and reports `Closed` where no inbound behavior exists:

```rust
# use lattice_link_contract::NodeId;
# use lattice_reliable_contract::{
#     CloseReason, ReliableConn, ReliableError, ReliableRecvStream, ReliableSendStream,
#     ReliableTransport,
# };
# use std::future::Future;
#[derive(Default)]
struct MockSend {
    writes: Vec<Vec<u8>>,
    finished: bool,
    reset: bool,
}

impl ReliableSendStream for MockSend {
    fn write_all(
        &mut self,
        bytes: &[u8],
    ) -> impl Future<Output = Result<(), ReliableError>> + Send {
        self.writes.push(bytes.to_vec());
        async move { Ok(()) }
    }

    fn finish(&mut self) -> Result<(), ReliableError> {
        self.finished = true;
        Ok(())
    }

    fn reset(&mut self) -> Result<(), ReliableError> {
        self.reset = true;
        Ok(())
    }
}

#[derive(Default)]
struct MockRecv {
    incoming: Vec<u8>,
}

impl ReliableRecvStream for MockRecv {
    fn read(
        &mut self,
        buf: &mut [u8],
    ) -> impl Future<Output = Result<Option<usize>, ReliableError>> + Send {
        async move {
            if self.incoming.is_empty() {
                return Ok(None);
            }
            let len = self.incoming.len().min(buf.len());
            buf[..len].copy_from_slice(&self.incoming[..len]);
            self.incoming = self.incoming[len..].to_vec();
            Ok(Some(len))
        }
    }
}

struct MockConn {
    remote: NodeId,
}

impl ReliableConn for MockConn {
    type Send = MockSend;
    type Recv = MockRecv;

    fn open_bi(
        &self,
    ) -> impl Future<Output = Result<(Self::Send, Self::Recv), ReliableError>> + Send {
        async { Ok((MockSend::default(), MockRecv::default())) }
    }

    fn accept_bi(
        &self,
    ) -> impl Future<Output = Result<(Self::Send, Self::Recv), ReliableError>> + Send {
        async { Err(ReliableError::Closed) }
    }

    fn remote_id(&self) -> NodeId {
        self.remote
    }

    fn close(&self, _reason: CloseReason) {}
}

struct MockTransport {
    local: NodeId,
}

impl ReliableTransport for MockTransport {
    type Conn = MockConn;

    fn connect(
        &self,
        peer: NodeId,
    ) -> impl Future<Output = Result<Self::Conn, ReliableError>> + Send {
        async move { Ok(MockConn { remote: peer }) }
    }

    fn accept(&self) -> impl Future<Output = Result<(NodeId, Self::Conn), ReliableError>> + Send {
        async { Err(ReliableError::Closed) }
    }

    fn local_id(&self) -> NodeId {
        self.local
    }

    fn shutdown(&self) -> impl Future<Output = ()> + Send {
        async {}
    }

    fn network_changed(&self) {}
}

let transport = MockTransport {
    local: NodeId::from_bytes([1; 32]),
};
assert_eq!(transport.local_id(), NodeId::from_bytes([1; 32]));
let connect = transport.connect(NodeId::from_bytes([2; 32]));
drop(connect);
```

Consumers compose generically over the traits, so tests can substitute fake transports.

## Current limitations

- No stream types beyond bidirectional streams; unidirectional streams are not part of the contract yet.
