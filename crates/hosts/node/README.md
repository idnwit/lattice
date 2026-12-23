# lattice-node

Reusable node runtime composition for Lattice proof-of-concept nodes. This crate loads validated pairing state once, binds real UDP connectivity, composes the hybrid link, QUIC reliable transport, and RPC facade, then drives them on one owner thread. It is a library building block for the node binaries, not a CLI and not a product daemon.

## Quick start

```rust,no_run
use lattice_node::{NodeOptions, NodeRuntime};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

# fn example() -> Result<(), lattice_node::NodeError> {
let options = NodeOptions::new(
    PathBuf::from("/tmp/lattice-node"),
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9001),
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9000),
);
let mut node = NodeRuntime::start(&options)?;
println!("local peer: {}", node.local_id());
node.shutdown()?;
# Ok(())
# }
```

Startup requires an existing valid `config.toml` in the data directory. The identity key follows pairing first-use creation rules. Startup pins and configured peer chains are installed before the transport owner thread starts. The runtime never reloads the file. PAIR-52 is the single live configuration exception: an added, replaced, or dropped pin. `NodeHandle::live_pin` installs exactly one pin and chain set; a product node goes through the pairing service below, which also persists it. No restart is needed.

## Interface

- `NodeRuntime::start` constructs and starts the runtime.
  `NodeRuntime::start_with_config` does the same from a config snapshot
  the caller already loaded, so a daemon reads `config.toml` once (LD-5).
- `NodeHandle::local_id` returns the local connectivity identity.
- `NodeHandle::connect` and `connect_with_timeout` open or reuse the reliable RPC connection to one peer.
- `NodeConn::{unary_call, streamed_call, open_channel}` and their timeout variants are synchronous typed helpers over RPC.
- `NodeConn::rpc` returns the connection's asynchronous `RpcConn` for calls opened from the caller's executor.
- `NodeConn::close` passes through fire-and-forget reliable connection close.
- `NodeHandle::dialer` returns a clonable async `NodeDialer` for callers with their own executor; its `connect` waits for an RL-15 re-dial instead of dialing (RL-27). `NodeConn::into_rpc` hands over the async `RpcConn`.
- `NodeHandle::live_pin(peer, chains)` submits one pairing-validated replacement pin without blocking.
  `Ok` means the bounded eight-command queue accepted it. `LivePinError` reports an invalid connectivity identity, a self-pin, a full queue, or owner shutdown. Accepted commands are applied in order while the owner runs. No completion acknowledgement exists. Status snapshots report connectivity changes, not command application itself. Chain replacement precedes first-time admission. Existing peers skip redundant pinning. Unchanged chains do not tear down an existing session or handshake (CX-57), though installation can still trigger initiation for a sessionless peer. Changed chains follow `add_chains` replacement semantics.
- `NodeHandle::peer_status` and `status_snapshot` return the latest read-only state, path, and RTT (CX-68) snapshots published by the owner loop for startup and live pins alike; `status_watch` wakes on each new snapshot.
- `NodeHandle::link_error_count` returns the monotonic count of link error reports observed by the owner.
- `NodeHandle::owner_wakeups` returns the monotonic count of owner-loop wakeups (LD-13).
- `NodeHandle::shutdown` gracefully closes QUIC, stops the owner loop, and joins its thread.

## Restart-free pairing

`latticed` and the deck call `NodeHandle::start_pairing` once, right after start. The development `lattice node run` does not.

```rust,no_run
use lattice_node::{DataDirLock, NodeOptions, NodeRuntime};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;

# fn example(data_dir: &Path, peer: lattice_pairing::PeerPin) -> Result<(), Box<dyn std::error::Error>> {
let bind = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9001);
let lock = DataDirLock::acquire(data_dir)?;
let mut node = NodeRuntime::start(&NodeOptions::configured(data_dir.into(), bind))?;
let pairing = node.start_pairing(data_dir, lock)?;
let mut states = pairing.states();
pairing.add(peer)?;
let _pending = states.borrow_and_update().clone();
node.shutdown()?;
# Ok(())
# }
```

| Part | Owns |
|---|---|
| `pending` | the deadlines of pending pins, a pure state machine: time in, expired peers out (`PAIR_CONNECT_TTL`, 60 s) |
| `PinBook` | the pins added to a running node and the worker's invite (`PAIR_INVITE_TTL`, 300 s): install, save, and take back over a `PinInstaller` |
| `PairingHandle` | clonable access to the one thread that owns the book: `add`, `cancel`, `open_invite`, `states` |
| `ControlServer`, `ControlClient`, `DataDirLock` | the control socket `NODE_SOCKET` and the data dir lock (PAIR-75) |

- A deck adds the pin parsed from an invite payload. Without a `secret` it is `pair.json` (PAIR-49). The deck sends the secret with its `[node] name`, else the host name (PAIR-80), in every handshake until the worker is saved.
- A worker opens an invite with `open_invite`. The returned `OpenInvite` gives the payload and then one `InviteOutcome`: `Paired`, `Timeout`, `Replaced`, or `Failed`. Dropping it closes the invite.
- A new pin lives in memory and in connectivity only. It is written to `config.toml`, atomically and without the secret, at the first authenticated QUIC connection with that peer. A node restart forgets it.
- A deck attempt with a secret is saved only at the connection made after the worker answered that secret. So pairing again over a live connection closes it and connects once more.
- An attempt expires, is cancelled, or fails with `config.io` when the write fails. A new peer is then unpinned and removed from connectivity, so its connections close (RL-7). A peer that was saved before keeps its old pin, and its old addresses are installed again.
- `PairingHandle::states` watches `PinState::{Pending, Paired, Expired, Failed}` for a UI. `cancel` returns after the attempt ended: a state that still reads `Paired` was saved first; a cancelled one reads `Expired`.
- The config is read again before the write, so a table another command wrote is kept.

The socket is owner-only: it is bound inside a `0700` directory, set to `0600`, then renamed to `node.sock`. The lock file `node.lock` keeps a second process out as `node.in_use` and lets a crashed node's socket file be replaced. A data dir too long for `sockaddr_un` (107 bytes on Linux, 103 elsewhere) is addressed through `/proc/self/fd/<n>` on Linux; elsewhere it is `node.socket_path`. A request is a line `<verb> <length>` and then that many payload bytes, at most the pairing bound, within 5 seconds, with at most 8 clients at once. The client keeps its write side open, so its end of stream means "the client went away".

| Request | Answer |
|---|---|
| `invite 0` on a worker | `ok <payload>`, then `paired <peer_id> <name>`, `replaced`, or `error <code>` |
| `invite 0` on a deck | `error node.not_running` |
| any other verb | `error node.unsupported` |

## Inbound accept

Production binaries such as `latticed` (LD-7 to LD-10 of `docs/specs/operations/05-latticed.md`) serve inbound connections without the `testkit` feature through the contract below. The testkit server consumes the same stream.

1. `NodeHandle::incoming()` returns the node's one `Incoming` stream of authenticated inbound connections, each item a `(NodeId, NodeConn)`.
2. The stream is single-consumer: the first call takes it, and every later call fails with a `NodeOpError`.
3. The API is available without any cargo feature.
4. `NodeConn::incoming()` returns that connection's stream of inbound `NodeIncoming::{Call, Channel}` items, again single-consumer per connection.
5. A `Call` exposes its method name before the caller reads the request, so a router can reset an unknown method per RPC-26.
6. Both streams are asynchronous and cancel-safe, and waiting on them never busy-polls the owner loop.
7. Backpressure comes from the reliable transport's existing connection and stream bounds (`MAX_STREAMS` of RL-18 and the QUIC endpoint connection limits), never from a queue in this crate.
8. A connection failure ends the stream instead of retrying, so a persistent failure cannot spin the owner; a bad stream is skipped, and `MAX_CONSECUTIVE_BAD_STREAMS` (32) in a row close the connection (RPC-38, RPC-39).
9. `NodeHandle::shutdown` ends every stream after pending accepts fail with `Closed` per RL-25.
10. A node built with `testkit` serves its fixtures through this same stream, so production and testkit serving are mutually exclusive on one node.

Timeout expiry is a caller-local wait boundary, never wire cancellation. A timed-out read may already have consumed later bytes inside the transport, so the intended probe pattern is simple: report the deadline, close the connection when available, and do not reuse that timed-out stream or channel. Short-lived probes can alternatively shut down the whole probe node.

The explicit `testkit` feature forwards `lattice-rpc/testkit` and serves the protocol fixtures `test.echo`, `test.stream`, and test channel-id 1 accept-side echo. Production binaries must not enable this feature.

## Runtime design

Complexity stays inside this host brick. `NodeOptions` is the entire construction input: data directory, UDP bind endpoint, and relay source. A nonzero-IP bind endpoint is supplied as the direct local candidate after the socket is bound; wildcard binds supply none.

No interface enumeration exists here. The single owner thread drives `ReliableQuic<LinkHybrid<UdpIo>>`; there is no tokio runtime feature or dependency. Public synchronous helpers use a tiny local polling helper over the transport's bounded tokio synchronization commands.

The owner has no fixed tick (LD-13). Each turn it pumps the transport, then blocks in `UdpIo::wait` until one of these ends the wait:

| Event | Source |
|---|---|
| datagram, or a blocked send can resume | UDP socket readiness |
| accepted transport command or network change | the transport's `WakeFn`, rung through `UdpWake` |
| accepted live-pin command | the bounded synchronous pin queue, drained before `transport.drive`, ringing the same `UdpWake` |
| stop | `NodeHandle::shutdown` rings the same `UdpWake` |
| next QUIC or link deadline | the wait's timeout; none when nothing is due |

An expired deadline still waits `MIN_OWNER_WAIT` (1 ms), so the loop never spins. One turn receives at most `MAX_DATAGRAMS_PER_TURN` (64) datagrams, so a flood cannot starve commands, timers, or a stop (LD-25); the next turn then starts at once. `NodeHandle::owner_wakeups` counts turns: an idle node with nothing due keeps it flat, and the runtime test asserts zero wakeups over an idle window. The loopback testkit test checks that ten sequential unary calls and ten sequential channel echoes each answer in order; its per-operation deadlines are hang backstops, not latency bounds.

UDP, peer, stream, and fixture failures are contained to their operation or serving thread. They do not stop the owner loop.

## Pairing and addressing limits

`NodeOptions::new` takes an explicit relay endpoint to register at, as the development `node run --relay` does (DCLI-3). `NodeOptions::through` never registers and dials every pinned peer through the given relay, as `node probe` does. `NodeOptions::configured` reads the startup config's optional `[relay] addr` instead (PAIR-36, LD-4); without one, and on a deck (PAIR-77), the node runs `HybridEngine::without_relay` and registers nowhere (PAIR-39). Relayed chains of pinned peers work either way (CX-72). The endpoint's reachability is not validated at construction; direct paths can still be used when connectivity proves them.

Local `[node] chains` remain pairing advertisement payload data in this PoC. The runtime does not install them as local connectivity input, rewrite them, or validate them against `--bind`; callers must keep advertised chains operationally consistent with the socket or external address they intend peers to dial. Configured chains on pinned peers are installed as remote dialing evidence.

## Link errors and testkit fan-out

Ordinary UDP datagram loss is silent and is not counted as a link error. The hybrid link reports persistent receive-side I/O failure after consecutive failures and reports send-side pump failure out-of-band; `link_error_count` increments for each such report, without claiming every send error is permanent. A nonzero count is historical evidence, while continued growth means the failure is still being observed.

The testkit uses one accept thread, one thread per accepted connection, and one thread per accepted call or channel at PoC scale. Fan-out is finite because QUIC caps connection states endpoint-wide at 64, live connections per peer at 2, and concurrent bidirectional streams per connection at 128. If serving-thread creation or handoff fails, the connection is closed or the stream is reset rather than leaving the opener silently hanging.

The identity seed is shared between the Noise hybrid engine and QUIC through a controlled `NodeKey` clone in `lattice-identity`. Both copies are independently zeroized on drop and no unzeroized seed copy is exposed.

## Inbound accept implementation

```rust,no_run
use lattice_node::{NodeIncoming, NodeOptions, NodeRuntime};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

# async fn example() -> Result<(), Box<dyn std::error::Error>> {
let any = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9000);
let mut node = NodeRuntime::start(&NodeOptions::new(PathBuf::from("/tmp/w"), any, any))?;
let mut incoming = node.incoming()?;
while let Some((_peer, mut conn)) = incoming.next().await {
    let mut streams = conn.incoming()?;
    while let Some(item) = streams.next().await {
        match item {
            NodeIncoming::Call(call) => drop(call.method().len()), // route, then dispatch
            NodeIncoming::Channel(_channel) => {}
        }
    }
}
# Ok(())
# }
```

`Incoming` and `NodeConnIncoming` each keep their in-flight accept future inside the stream, so dropping a `next()` call loses no connection or stream. This matters most for `NodeConnIncoming`, whose accept reads the stream header after the transport accept. Single-consumer misuse fails with `NodeOpError::Taken`. `NodeIncoming` is `lattice_rpc::Incoming` over the QUIC streams.

`Incoming` re-checks the owner's current pin set. That set contains startup pins and successfully applied live pins. Any other peer is closed as `Refused`. Connectivity already drops unpinned peers (CX-42), so this check is a second gate. Only a dropped pending pin removes a peer from the set. A deck that proves an invite's secret joins it before its connection is accepted.

Dropping a stream refuses nothing. Connections and streams that are not taken stay inside the transport's bounds until shutdown or until the peer closes them; QUIC keepalives (RL-14) keep an idle connection open, so an idle peer does not end them.

The testkit server consumes the stream only through the explicit `NodeHandle::serve_testkit`, which `lattice node run` calls. This keeps the production API testable in `--all-features` builds while testkit and production serving stay mutually exclusive on one node.
