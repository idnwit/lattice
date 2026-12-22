# `lattice-rpc`

Shared RPC and channel protocol over `lattice-reliable-contract` streams.
It implements `docs/specs/core/03-rpc.md` without a transport implementation or executor.

## Responsibilities

- Frame codec: u32 big-endian length prefix and 1 MiB maximum payload, length capped before allocation.
- Strict postcard stream headers, with `Call = 0` before `Channel = 1`.
- One-shot calls: header, request frame, caller finish, response frame, callee finish.
- Raw-byte one-shot calls (`unary_call_bytes`) for methods whose payloads are opaque bytes, such as app intents.
- Streamed calls: metadata frame, then raw payload bytes until callee finish.
- Registry mirror: channel 0 `sync`; channel 1 `test` behind `testkit`.
- Thin generic adapters over `ReliableTransport` and `ReliableConn`.
- Explicit method registration and dispatch.
- Dot-boundary prefix registration for open-ended namespaces such as `app.<app-id>.<iid>.<action>`.
- Testkit handlers for `test.echo` and `test.stream`.

## Not responsible for

- No sockets, cryptography, QUIC, reconnects, or peer-link management.
- No executor, owner task, locks, or shared mutable stream state.
- No timeout policy; timeouts are caller policy (RPC-6).
- No application error taxonomy; application errors use method responses (RPC-21).
- Channel ids are the registry rows of `docs/specs/core/03-rpc.md`: sync, intent, and the testkit id.
- No compression or app-defined channel ids in v1.

## Use

`RpcPeer` adapts a transport; `RpcConn` adapts one connection.
This mock shows the implementor-facing shape without a network or runtime:

```rust
# use lattice_link_contract::NodeId;
# use lattice_reliable_contract::{
#     CloseReason, ReliableConn, ReliableError, ReliableRecvStream, ReliableSendStream, ReliableTransport,
# };
# use lattice_rpc::{RpcPeer, StreamHeader, encode_frame, encode_header};
# use std::future::Future;
struct MockSend;
struct MockRecv;
struct MockConn { remote: NodeId }
struct MockTransport { local: NodeId }
impl ReliableSendStream for MockSend {
    fn write_all(&mut self, _: &[u8]) -> impl Future<Output = Result<(), ReliableError>> + Send {
        async move { Ok(()) }
    }
    fn finish(&mut self) -> Result<(), ReliableError> { Ok(()) }
    fn reset(&mut self) -> Result<(), ReliableError> { Ok(()) }
}
impl ReliableRecvStream for MockRecv {
    fn read(&mut self, _: &mut [u8])
        -> impl Future<Output = Result<Option<usize>, ReliableError>> + Send
    {
        async move { Ok(None) }
    }
}
impl ReliableConn for MockConn {
    type Send = MockSend;
    type Recv = MockRecv;
    fn open_bi(&self)
        -> impl Future<Output = Result<(Self::Send, Self::Recv), ReliableError>> + Send
    {
        async { Ok((MockSend, MockRecv)) }
    }
    fn accept_bi(&self)
        -> impl Future<Output = Result<(Self::Send, Self::Recv), ReliableError>> + Send
    {
        async { Err(ReliableError::Closed) }
    }
    fn remote_id(&self) -> NodeId { self.remote }
    fn close(&self, _: CloseReason) {}
}
impl ReliableTransport for MockTransport {
    type Conn = MockConn;
    fn connect(&self, peer: NodeId)
        -> impl Future<Output = Result<Self::Conn, ReliableError>> + Send
    {
        async move { Ok(MockConn { remote: peer }) }
    }
    fn accept(&self) -> impl Future<Output = Result<(NodeId, Self::Conn), ReliableError>> + Send {
        async { Err(ReliableError::Closed) }
    }
    fn local_id(&self) -> NodeId { self.local }
    fn shutdown(&self) -> impl Future<Output = ()> + Send { async {} }
    fn network_changed(&self) {}
}
let peer = RpcPeer::new(MockTransport { local: NodeId::from_bytes([1; 32]) });
assert_eq!(peer.transport().local_id(), NodeId::from_bytes([1; 32]));
drop(peer.connect(NodeId::from_bytes([2; 32])));
let header = encode_header(&StreamHeader::Channel { channel_id: 0 }).expect("header");
let frame = encode_frame(header.as_ref()).expect("frame");
assert_eq!(frame.len(), 4 + header.len());
```

Drive calls on the caller's executor.
Pass accepted calls to `MethodRouter::dispatch` and channels to their owner spec.

## Method routing

- Exact registrations (`register_unary`, `register_streamed`, and typed variants) always win.
- Otherwise the longest registered prefix handles the call.
- Prefixes match at dot boundaries only: `app` and `app.` match `app.1.open` but never `apple.x`.
- Prefix handlers (`register_unary_prefix`, `register_streamed_prefix`, and typed variants) receive the full method string so they can parse and resolve open-ended methods.
- Re-registering the same method or prefix replaces its handler.
- Unmatched methods reset the stream and fail with `RpcError::UnknownMethod`, same as before.

## Cancellation and close

- Cancellation is explicit stream reset, not a control message.
- Use `OutgoingCall::cancel`, `ChannelWriter::reset`, or `StreamedResponseWriter::reset`.
- Dropping a pending convenience future is not specified cancellation.
- It drops local halves; wire teardown depends on the reliable implementation.
- Keep the `OutgoingCall` value when the peer must observe reset.
- Finish is legal only at a frame boundary.
- Readers treat a partial length or payload followed by finish as protocol failure.
- Frames over 1 MiB are rejected before payload allocation.

## Test fixtures

- The `testkit` cargo feature is off by default.
- Building with `--features testkit` is this crate's explicit test-only mode.
- It exposes `test.echo`, `test.stream`, and channel id 1.
- Production node binaries must not enable it (RT-1 and RT-11).

## Current limitations

- Reset after a finished send direction can surface `ReliableError::Closed`.
- Channel semantics beyond framing and routing belong to owner specs.
