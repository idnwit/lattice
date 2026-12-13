# `lattice-reliable-memory`

In-process bounded implementation of the reliable connection contract, for deterministic tests and temporary demo hosts.

## Responsibilities

- `conn_pair` builds two connected `ReliableConn` ends with fixed `NodeId`s.
- Bidirectional streams with bounded writes, graceful `finish`, preemptive `reset`, and end-of-stream reads.
- Connection-wide `close` from either end: pending and later operations on both ends fail `Closed`.

## Not responsible for

- `ReliableTransport`: no dialing, accepting of connections, or peer table. Compose pairs directly.
- Loss, reordering, latency, or fault injection. Tests that need faults keep their own fakes.
- Close reasons on the peer side; both ends only observe `Closed`.

## Design

Key types:

| Type | Role |
|---|---|
| `MemoryConn` | Cloneable handle to one connection end; implements `ReliableConn` |
| `MemorySendStream` / `MemoryRecvStream` | Stream halves over bounded `tokio::sync::mpsc` queues |

Data flow:

1. `open_bi` builds a stream pair and queues the acceptor's halves toward the peer end, bounded by `ACCEPT_BACKLOG`.
2. `accept_bi` sends a `oneshot` reply to its own end's accept broker and awaits the halves.
3. Each `write_all` queues one chunk, bounded by `STREAM_QUEUE_LEN` writes per direction.
4. `finish` sends an end marker; the reader returns `Ok(None)` after the buffered bytes.
5. `reset` sends a reset marker; the reader fails `Closed` before any buffered bytes. Dropping an open send half delivers the buffered bytes, then fails the reader `Closed`.

Accept broker thread: `accept_bi` takes `&self`, but receiving needs `&mut`. With no locks allowed, each end runs one plain OS thread that owns its inbound queue and pairs accept requests with inbound streams. The thread exits only when every handle (clones included) of its own end, or every handle of the peer end, is dropped; `close` does not stop it. An `accept_bi` cancelled before the broker hands it a stream loses nothing: the stream goes to the next accept. `accept_bi` is not cancel-safe after hand-over: dropping its future between the hand-over and its completion drops that stream, which the peer then sees as an aborted stream. The thread needs no async runtime; the crate uses Tokio only for its `sync` primitives.

Invariants:

- Every queue is bounded; a full queue backpressures the caller.
- Dropping handles never closes the connection; only `close` does.
- Bytes arrive in write order; a direction ends exactly once, as EOF or `Closed`.

## Quick start

```rust
use lattice_link_contract::NodeId;
use lattice_reliable_contract::{ReliableConn, ReliableRecvStream, ReliableSendStream};
use lattice_reliable_memory::conn_pair;

async fn ping() -> Result<(), lattice_reliable_contract::ReliableError> {
    let (a, b) = conn_pair(NodeId::from_bytes([1; 32]), NodeId::from_bytes([2; 32]))?;
    let (mut send, _recv) = a.open_bi().await?;
    let (_send, mut recv) = b.accept_bi().await?;
    send.write_all(b"ping").await?;
    send.finish()?;
    let mut buf = [0_u8; 4];
    assert_eq!(recv.read(&mut buf).await?, Some(4));
    assert_eq!(recv.read(&mut buf).await?, None);
    Ok(())
}
```

## Current limitations

- One broker thread per end; a pair costs two OS threads until every handle of an end is dropped.
- `accept_bi` is not cancel-safe once the broker has handed it a stream.
