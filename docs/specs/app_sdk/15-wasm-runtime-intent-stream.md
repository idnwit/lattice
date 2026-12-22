# WASM runtime intent stream
Status: draft
Owns: the ordered intent channel from a deck viewer attachment to a worker, and the deck and worker bounds on unanswered intents.
Abstract: a deck sends the intents of one viewer attachment on one long-lived channel, so no intent waits for an earlier answer. The worker runs each frame as its own intent transaction of [15-wasm-runtime-host.md](15-wasm-runtime-host.md) and answers frames in order. Count and byte bounds on the deck, a read window on the worker, and stream flow control of [../core/03-rpc.md](../core/03-rpc.md) replace dropping.

## Wire
| Direction | Frame | Canonical postcard |
|---|---|---|
| deck to worker | `IntentFrame` | `{ method: string, payload: bytes }` |
| worker to deck | `IntentReply` | `0 = served(bytes)`, `1 = unserved`, append-only |

```mermaid
sequenceDiagram
    participant D as Deck
    participant W as Worker
    D->>W: open channel-id 2
    D->>W: IntentFrame 1
    D->>W: IntentFrame 2
    W->>D: IntentReply 1
    W->>D: IntentReply 2
```

- WH-103: A deck sends viewer intents on the `intent` channel of the RPC registry, while other callers may use one-shot intent calls.
- WH-104: A deck opens at most one intent channel per viewer attachment, at the first intent.
- WH-46: The deck writes intent frames in viewer action order and never waits for a reply before the next frame.
- WH-105: Each frame carries the PM-7 wire method and the payload of the equivalent one-shot call.
- WH-106: The worker answers every frame with exactly one reply, in frame order.
- WH-107: `served` carries the exact response bytes of the equivalent one-shot call.
- WH-108: `unserved` stands for every case that resets a one-shot call, and the channel stays open.
- WH-109: Each frame runs as its own transaction with its own outcome.
- WH-110: A frame that does not decode resets the channel.

## Deck bounds
| Constant | Meaning | Value |
|---|---|---|
| `DECK_INTENT_PENDING_LEN` | max unanswered intents of one attachment, unsent ones included | code const |
| `DECK_INTENT_PENDING_BYTES` | max method plus payload bytes of those intents, at least one maximum intent | code const |
| `DECK_CHANNEL_STREAMS_MAX` | channel streams of one connection, subscriptions included, at which no intent channel opens | 112 |

- WH-47: Unanswered intents of one attachment never exceed either bound.
- WH-48: An intent that would exceed a bound is refused and never sent, and the UI layer reports the refusal.
- WH-121: At `DECK_CHANNEL_STREAMS_MAX` the deck refuses the intent under WH-48, because an open past `MAX_STREAMS` of [../core/02-reliable.md](../core/02-reliable.md) waits without an error.
- WH-49: The deck never retries a refused, reset, or failed intent.
- WH-50: Dropping a viewer attachment discards its unwritten intents and finishes the send direction.
- WH-111: A channel that ends or loses its connection discards unwritten intents unsent.
- WH-112: The deck reports every intent left unanswered by such a channel as reset.
- WH-113: The next intent of a live attachment opens a new channel.

## Worker backpressure
| Constant | Meaning | Value |
|---|---|---|
| `INTENT_STREAM_WINDOW` | max frames of one channel read and not yet answered | code const |
| `INTENT_STREAM_METHOD_MAX_BYTES` | longest wire method of a frame the worker holds | code const |

- WH-114: The worker reads no frame past `INTENT_STREAM_WINDOW`, so stream flow control slows the deck.
- WH-115: Stream intents take a place in the WH-54 FIFO only while it holds under half of `PROC_HOST_QUEUE_LEN` entries.
- WH-116: A stream intent without a place waits in order and is never refused for that reason.
- WH-120: A frame over `INTENT_STREAM_METHOD_MAX_BYTES` or `MAX_INTENT_BYTES` is `unserved` and its bytes are dropped unsubmitted.
- WH-117: A worker runs every frame it reads from a finished channel, even when it cannot write the reply.

## Lifecycle
| Event | Behavior |
|---|---|
| Runner trap and recovery | The failed frame is `unserved`; later frames reach the recovered runner |
| Package replacement | Frames address application id and `iid`, so the channel stays |
| Instance closing, `failed`, or removed | Each frame is `unserved` |
| Several decks on one instance | Each has its own channel; order holds per channel only |
| Detach and attach again | Order holds within one attachment only |
| Worker released before the `intent` channel | It stops accepting streams on that connection at the first intent channel |

- WH-119: A deck and its worker upgrade together in v1, because an older worker lacks RPC-38 and no fallback to one-shot intents exists.
