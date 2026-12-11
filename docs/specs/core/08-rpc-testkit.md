# RPC test fixtures

Status: draft
Owns: the test-only RPC methods and test channel profile used for protocol conformance.
Composes [03-rpc.md](03-rpc.md); it does not redefine stream, framing, close, or cancellation semantics.

Abstract: RPC conformance needs exact fixtures independent of any product capability. These fixtures exist only in an explicit test-only node mode, never in production node binaries. All typed payloads are postcard-encoded; framing and stream semantics are those of [03-rpc.md](03-rpc.md).

## Test-only mode

- RT-1: Test methods live only under the `test` namespace and test channel-id 1, and a node opens or accepts them only in explicit test-only mode.
- RT-2: Production node binaries must not include or enable test-only mode; the build mechanism that carries the mode is implementation architecture, not this contract.
- RT-3: A node outside test-only mode resets `test` calls and channel-id 1 streams exactly as unknown methods or channels.

## `test.echo`

- RT-4: `test.echo` is a one-shot call whose request is `EchoReq { data: bytes }` with `data` at most 4096 bytes.
- RT-5: Its response is enum `EchoResp` with exactly these variants in this order: `0 = Ok { data: bytes }`, echoing the request `data` verbatim; `1 = Err { message: string }`.
- RT-6: A request over the byte bound yields `Err` and never resets a well-formed stream.

## `test.stream`

- RT-7: `test.stream` is a streamed-response call whose request is `StreamReq { count: u32, chunk_len: u32 }` with `count` at most 1024 and `chunk_len` at most 4096.
- RT-8: Its metadata frame is enum `StreamMeta` with exactly these variants in this order: `0 = Meta { total_len: u64 }`, `1 = Err { message: string }`.
- RT-9: On `Meta`, `total_len` equals `count * chunk_len` and exactly that many raw payload bytes follow: `count` chunks in order, chunk `i` filled with byte value `i mod 256`, then finish.
- RT-10: On `Err` caused by violated bounds, no payload bytes follow and the callee finishes after the metadata frame.

## Test channel

- RT-11: Channel-id 1 is the `test` channel registered by [03-rpc.md](03-rpc.md) and is available only in test-only mode.
- RT-12: Test-channel messages are opaque framed byte strings; their payload schema is chosen by the harness.
- RT-13: On one channel instance, the accepting peer echoes every received message verbatim and in order, while the opening peer never echoes messages on that instance.
- RT-14: When the opening peer finishes its send direction, the accepting peer finishes its send direction after echoing every message received before that finish.

## Open questions

- TBD: whether later conformance modes need negative-fixture methods for malformed dynamic behavior rather than only static wire fixtures.
