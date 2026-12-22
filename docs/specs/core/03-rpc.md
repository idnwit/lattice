# RPC and channels

Status: draft
Owns: call semantics, stream lifecycle, framing, and the channel-id registry for all inter-node traffic

Abstract: RPC defines how peers use the streams that [02-reliable.md](02-reliable.md) provides. A call is one bidirectional stream: request, response, close. Long-lived traffic uses named channels, each a stream opened for an id from the single registry this spec owns.

Cancellation, timeout, and backpressure add no machinery here. They fall out of stream close, caller policy, and flow control. Everything above 02-reliable.md speaks this layer's language.

Two stream patterns, nothing else:

| Pattern | Lifetime | Stream carries | Used for |
|---|---|---|---|
| One-shot call | one request, one response, close | exactly 2 messages | request/reply work |
| Named channel | open-ended | framed messages per owner spec | sync, logs, tty, … |

```mermaid
sequenceDiagram
    participant C as Caller
    participant S as Callee
    C->>S: open stream, write call header, write request, finish send
    S->>C: write response, finish send
    Note over C,S: stream fully closed
```

```mermaid
sequenceDiagram
    participant A as Peer A
    participant B as Peer B
    A->>B: open stream, write channel header carrying channel-id N
    loop channel lifetime
        A->>B: framed messages
        B->>A: framed messages
    end
    Note over A,B: both sides finish to end the channel instance
```

Numbered rules:

- RPC-1: A call or channel runs on one stream of the reliable connection to a specific `peer_id`, opened via the connect/accept contract of [02-reliable.md](02-reliable.md).
- RPC-2: A call is exactly one bidirectional stream; the stream is the call.
- RPC-3: There is no connection-level request routing and no multiplexed message ids.
- RPC-4: Cancellation is closing or resetting the stream; no cancel message exists.
- RPC-5: Either side may cancel a call or channel at any time.
- RPC-6: Timeouts are the caller's own policy; this spec defines no timeout machinery.
- RPC-7: Backpressure is stream flow control alone; this spec adds no mechanism.
- RPC-8: A channel is a stream opened for a channel-id from the registry below.
- RPC-9: The registry in this spec is the only source of channel-ids; other specs reference rows, never assign ids.
- RPC-10: The count of concurrent calls and channels to one peer is bounded by the stream limit of [02-reliable.md](02-reliable.md).

## Stream header

- RPC-11: The first frame on every stream is a header identifying the stream's purpose.
- RPC-12: The header is either a call header naming the target method or a channel header carrying the channel-id as u32.
- RPC-13: A callee reads the header before any other frame and rejects a malformed header by resetting the stream.
- RPC-14: The header is the canonical postcard encoding of enum `StreamHeader` with exactly these variants in this order — `0 = Call { method: string }`, `1 = Channel { channel_id: u32 }` — normative byte-for-byte for independent implementations, and a callee sends no header back on a call stream.
- RPC-38: A stream whose header is bad or unread fails alone, and the worker keeps accepting on the connection.
- RPC-39: After `MAX_CONSECUTIVE_BAD_STREAMS` such streams with no good one between, the worker closes the connection.
- RPC-25: The stream header is itself one length-prefixed frame, framed exactly like every other message on the stream, so the callee can frame the stream before parsing anything.

## Framing

- RPC-15: Each message on a stream is one frame — a `FRAME_LEN_BYTES`-wide u32 big-endian length prefix counting payload bytes only, excluding the prefix itself, then exactly that many payload bytes — and a frame announcing more than `MAX_FRAME_LEN` payload bytes resets the stream.
- RPC-16: Payloads encode as canonical postcard per RPC-35.
- RPC-35: Canonical postcard means minimal varints and no trailing bytes.
- RPC-17: A one-shot call writes exactly one request frame after the call header and reads exactly one response frame, each carrying only the method contract's postcard payload with no generic RPC envelope, method id, or error wrapper at this layer.
- RPC-27: A streamed-response call instead reads one metadata frame — framed like any other frame, its postcard schema owned by the method contract — followed by raw payload bytes occupying the rest of the callee's send direction, terminated by finish.
- RPC-28: The method contract of the callee decides whether a call is one-shot or streamed-response; the caller knows the variant before dialing.
- RPC-29: A caller of a streamed response must tolerate partial delivery; recovery is restarting the call, and mid-stream resume does not exist.
- RPC-36: Dropping a pending frame read loses no bytes, so the next read resumes the same frame.
- RPC-37: A frame read that fails leaves its stream out of frame sync, so every later read on that stream fails too.

| Constant | Meaning | Value |
|---|---|---|
| `FRAME_LEN_BYTES` | length-prefix width, u32 big-endian | 4 |
| `MAX_FRAME_LEN` | largest accepted frame payload in bytes | 1 MiB (1048576) |
| `MAX_CONSECUTIVE_BAD_STREAMS` | bad streams in a row before the worker closes | code const |

## Close and cancel semantics

| Event | Initiator does | Peer observes |
|---|---|---|
| call: request sent | finish send side after the request frame | end of send direction |
| call: response sent | finish send side after the response frame | end of send direction |
| caller cancel | reset stream | reset, partial data discarded |
| callee failure | reset stream | reset before response frame |
| channel end-of-use | finish own send direction | end of that direction |

- RPC-18: A call's stream is fully closed when both directions finish; a reset on either side aborts the call.
- RPC-19: A caller treats a stream that closes or resets before the response frame as call failure.
- RPC-20: A channel is long-lived; either side may finish its send direction to signal end-of-use, and the channel instance is done when both directions finish.
- RPC-21: No error-code taxonomy exists in this layer; application errors travel inside responses.

## Channel-id registry

The canonical table. Columns: id, name, owner spec, opened by, direction, lifetime.

| id | name | owner spec | opened by | direction | lifetime |
|---|---|---|---|---|---|
| 0 | sync | [04-sync-protocol.md](04-sync-protocol.md) | replica | bidirectional | one channel instance per sync stream |
| 1 | test | [08-rpc-testkit.md](08-rpc-testkit.md) | either peer | bidirectional | test-only mode only, gated per RT-1 |
| 2 | intent | app SDK intent stream (upper layer) | deck | frames deck to worker, replies back | one channel instance per viewer attachment |
| TBD | TBD: logs | TBD | TBD | TBD | TBD |
| TBD | TBD: tty | TBD | TBD | TBD | TBD |

- RPC-22: Ids are assigned by editing this registry; lowest free id wins.
- RPC-23: A peer opening an unknown channel-id resets the stream.
- RPC-26: A well-formed call header naming a method the callee does not serve resets that stream and the call fails; method names are namespaced and owned by method-registry specs outside this layer, never by channel-id registrations.
- RPC-24: Two simultaneous opens of the same channel-id yield two independent channels.
- RPC-30: The registry's opened-by column names an application role (such as `replica`), not a transport concept: the RPC layer routes every channel stream to the channel-id's owner regardless of which peer opened it, and the owner spec or channel factory enforces the opened-by rule by resetting violating streams.
- RPC-34: Finish of a send direction is legal only at a frame boundary; a finish mid-frame is a protocol failure, and the receiving side treats the stream or call as aborted, exactly as if reset.
- RPC-31: A channel instance is bound to its connection; the instance dies with the connection, and reconnecting peers open a fresh instance.
- RPC-32: v1 has no app-defined channel-ids; every id in use is a registry row.
- RPC-33: v1 streams are uncompressed; compression is deferred.

## Open questions

- TBD: what are the final ids, names, directions, and lifetimes of the logs and tty channels?
- TBD: should streams support compression, and is compression-oracle exposure acceptable when terminal output mixes attacker-controlled text and secrets?
