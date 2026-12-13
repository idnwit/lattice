# lattice-sync-channel

Binding of the sans-IO sync owner and replica engines to RPC channel-id 0
streams. One RPC channel instance carries exactly one sync stream, as required
by `docs/specs/core/03-rpc.md` and `docs/specs/core/04-sync-protocol.md`.

The crate is an adapter, not a node runtime. It owns no socket, reconnect
policy, executor, hidden task, lock, or shared mutable state. Hosts choose
threads or async tasks and drive every value explicitly.

## Public API

- [`OwnerService`] is the synchronous single-owner service for many accepted
  sync channels. It owns one `lattice_sync_owner::Owner`, allocates fresh
  monotonic local `ChannelId` values, validates that accepted RPC channels have
  `SYNC_CHANNEL_ID`, and routes inbound events and outbound owner actions.
- [`OwnerService::accept_channel`] returns an [`OwnerChannel`] driver. The
  caller drives `serve()` on a thread or executor of its choice.
- [`OwnerService::pump`] is synchronous and nonblocking. It drains inbound
  events first, then routes `Owner::poll_outbound` output in engine order.
  Wakeups and pump scheduling belong to the host. [`OwnerPump`] reports how
  much work one pump performed.
- [`OwnerService::owner_mut`] is the external apply/registration boundary.
  Mutate the engine only from the service owner thread or task, then pump.
- [`OwnerRouter`] is the routing half of `OwnerService` for hosts that own
  their `Owner` themselves (for example an app host). `accept_channel(&mut
  owner, channel)` and `pump(&mut owner)` borrow the engine per call; always
  lend the same engine. `OwnerService` is exactly `{ owner, router }`.
- [`serve_replica`] opens one fresh sync RPC channel and serves it for one
  persistent `&mut lattice_sync_replica::Replica` until [`ServeEnd`]. It never
  reconnects; whether and when to call it again is host policy.
- [`open_replica_channel`] is the replica-side mirror of `accept_channel`: it
  opens one fresh sync channel and returns an explicit [`ReplicaChannel`]
  driver plus a synchronous [`ReplicaLink`]. The replica owner calls
  `ReplicaLink::pump(&mut replica)`, or `pump_with(&mut owner, handle, poll)`
  when the replica is embedded (for example a deck bridge exposing
  `handle_replica_input` and `poll_replica_output`). The link yields
  `ChannelOpened`, frames in transport order with each frame's outputs routed
  before the next frame, then `ChannelClosed` once. Peer EOF and read errors
  travel behind every earlier frame; the driver acts on them only after the
  link acknowledges, so every forwarded frame's outputs (a `resync`, a reset)
  reach the wire first, exactly as the sequential `serve_replica` did.
  `ReplicaLink::ready` is the cancel-safe wakeup: await it, then pump.
  `serve_replica` drives both halves in one loop, a full link pump before
  every driver step.
- [`OwnerRouter::ready`] (and [`OwnerService::ready`]) is the cancel-safe
  owner-side wakeup: it resolves on an inbound channel event or when a parked
  output finds queue space. Local `Owner` mutation is the host's own wakeup.

## Compiling replica-side shape

```rust,no_run
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::RpcConn;
use lattice_sync_channel::{serve_replica, ServeEnd, SyncChannelError};
use lattice_sync_replica::Replica;

async fn subscribe<C: ReliableConn>(
    rpc: &RpcConn<C>,
    replica: &mut Replica,
) -> Result<ServeEnd, SyncChannelError> {
    serve_replica(rpc, replica).await
}
```

An externally owned replica uses the link instead of a borrow:

```rust,no_run
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::RpcConn;
use lattice_sync_channel::{open_replica_channel, SyncChannelError};
use lattice_sync_replica::Replica;

async fn attach<C: ReliableConn>(
    rpc: &RpcConn<C>,
    replica: &mut Replica,
) -> Result<(), SyncChannelError> {
    let (driver, mut link) = open_replica_channel(rpc).await?;
    // Run `driver.serve()` on a thread or task of the host's choice; it must
    // outlive the loop below. Here it is simply joined with the owner loop.
    let pump = async {
        loop {
            link.pump(replica);
            if link.is_closed() {
                return;
            }
            link.ready().await;
        }
    };
    let (end, ()) = tokio::join!(driver.serve(), pump);
    end.map(drop)
}
```

The owner-side shape is the same ownership inversion in reverse: the service
owner accepts an `Incoming::Channel`, calls `accept_channel`, hands the
returned `OwnerChannel` to an explicit serving thread or task, and calls
`pump()` from its own owner loop. Do not move `OwnerService` behind a lock to
share it with those channel drivers; bounded messages already cross that
boundary.

## Strict frame codec boundary

Every outbound `SyncMessage` is encoded with
`lattice_sync_wire::encode_message` and passed as already-encoded bytes to
`ChannelWriter::write_message`. Inbound RPC frames are obtained with
`ChannelReader::read_message`; the owner binding decodes those bytes with
`lattice_sync_wire::decode_message`, while the replica binding feeds raw bytes
to `ReplicaInput::Frame`, whose engine performs the same strict decode.

The binding deliberately never uses `read_postcard` or `write_postcard` for
sync messages. Ordinary postcard decoding accepts non-minimal varints, but
SP-101 makes non-canonical encodings malformed. Strict decode-then-reencode
equality is therefore part of the protocol boundary, not an optimization.

## Queue bounds and backpressure

`OWNER_COMMAND_QUEUE_LEN` is `JOURNAL_LEN + REPLICA_QUEUE_LEN + 1`
(currently 1024 + 256 + 1 = 1281). This covers a full journal catchup burst,
the bounded live queue, and one additional resync snapshot. Reset is not in
this FIFO: each channel has a separate one-shot reset control signal, so a
reset can preempt output still queued in memory. If repeated resyncs, migration
of earlier output, or a nonconforming custom journal ever fills the FIFO, the
service parks at most one message for that channel and retries it before
polling newer owner output. Catchup is not silently discarded because a queue
is full. Parking one channel head-of-line-blocks later owner output until
capacity returns; this simple global ordering is intentional in R3.

`REPLICA_FRAME_QUEUE_LEN` equals `OWNER_COMMAND_QUEUE_LEN`, so one owner
catchup burst fits between a replica driver and its link; more input
backpressures transport reads. `REPLICA_COMMAND_QUEUE_LEN` is
`RESYNC_MAX_ATTEMPTS + 2`: one `hello`, the resync burst, and one terminal
reset or finish. Replica commands are in-band and ordered, matching the old
sequential `serve_replica`: output written before a reset stays written. A
full command queue parks one command and stops feeding input until it is
accepted. The driver keeps serving commands while a frame waits for link
queue space, so the two queues cannot deadlock.

`OWNER_EVENT_QUEUE_LEN` is `RESYNC_MAX_ATTEMPTS + 2` (currently 5): one
`hello`, the bounded consecutive `resync` burst, and one close. This is burst
capacity, not an all-time peer message bound. The bound is service-wide, so
hostile or noisy peers backpressure their channel drivers instead of growing
memory without limit. Valid wrong-direction messages can occupy the same queue,
but they are terminal reset cases rather than a stream of useful control input.

The event and message FIFOs are bounded `tokio::sync::mpsc` channels; reset is
a bounded `tokio::sync::oneshot`. They are used only as synchronization
primitives and need no Tokio runtime; the tests drive futures with a small
no-runtime `block_on`. Tokio `select!` is biased first toward reset and then
toward already routed output, making driver progress deterministic for a fixed
input arrival order.

Unit tests keep a private fault-injecting fake (dropped deltas, failing reads
and writes). Tests in `tests/` bind externally owned engines over
`lattice-reliable-memory` connection pairs.

## Close and reset behavior

- A malformed or noncanonical frame on an owner channel resets immediately as
  an incompatible peer and is reported to the owner as `Closed`.
- Owner protocol violations such as a second `hello`, wrong-direction message,
  unknown stream, or schema mismatch are decided by the owner engine and sent
  to the driver through the reset control signal.
- Peer EOF is a graceful close at a frame boundary. The service first routes
  owner output already accepted before that close event is pumped, then marks
  the owner channel closed. The driver writes queued commands before finishing
  its own send direction. If the service closes first, the driver finishes but
  remains attached to the read half until peer EOF, so a channel ends only
  after both directions close (RPC-20). Because the service event receiver is
  gone in that case, `serve` reports `ServiceClosed` after completing the
  finish; this is the expected shutdown result, not a peer protocol failure.
- A write or read error is a transport close: the owner is notified, the
  driver returns the RPC error, and no reconnect is attempted.
- Owner-initiated reset is a hard abort. The control signal preempts every
  queued message not yet written to the transport, and no clean finish is
  attempted. Bytes already written before the signal wins the biased select
  cannot be withdrawn, matching stream-reset semantics.
- A `ReplicaChannel` whose link was dropped finishes its send direction and
  reports `ServiceClosed`, mirroring an owner channel whose service is gone.
- `serve_replica` and `ReplicaChannel::serve` return `ServeEnd::PeerFinished` after clean EOF,
  `ServeEnd::Reset` after the replica resets an incompatible peer, and
  `ServeEnd::Failed` when the replica exhausts its resync budget. Confirmed
  state and the resume point remain in the persistent `Replica` value.

## Ownership model

`OwnerService` has exactly one owner. Channel drivers never touch the `Owner`;
they send decoded inbound events to the service and receive encoded outbound
commands from it. `OwnerService::pump` mutates the engine and routing tables.
The replica side is even narrower: one `serve_replica` future exclusively
borrows the persistent replica for one channel lifetime, or the replica owner
pumps a `ReplicaLink` while the driver runs elsewhere. There are no std or
Tokio locks, atomics, unbounded channels, hidden tasks, or background threads
in this crate.

## Current limitations

Pumping is deliberately synchronous. A production host awaits `ready()` in
its owner loop alongside its own inputs and pumps after either, including
after local `apply` calls. That integration belongs to `crates/hosts`, not to
this leaf binding.

There is no owner-initiated graceful close for one individual channel because
`lattice_sync_owner::OwnerOutput` currently has only `Message` and `Reset`.
Service shutdown finishes channels cleanly; `Owner::remove_stream` resets them.
A per-stream end-of-use signal needs an owner-engine output contract first.
