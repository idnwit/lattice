# lattice-node

Reusable node runtime composition for Lattice proof-of-concept nodes. This crate loads validated pairing state once, binds real UDP connectivity, composes the hybrid link, QUIC reliable transport, and RPC facade, then drives them on one owner thread. It is a library building block for the later development CLI, not the CLI and not a product daemon.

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

Startup requires an existing valid `config.toml` in the data directory. The identity key follows pairing first-use creation rules. The configuration is an immutable startup snapshot: every pin and configured peer chain is installed before the transport owner thread starts, and the runtime never reloads pairing changes.

## Interface

- `NodeRuntime::start` constructs and starts the runtime.
- `NodeHandle::local_id` returns the local connectivity identity.
- `NodeHandle::connect` and `connect_with_timeout` open or reuse the reliable RPC connection to one peer.
- `NodeConn::{unary_call, streamed_call, open_channel}` and their timeout variants are synchronous typed helpers over RPC.
- `NodeConn::close` passes through fire-and-forget reliable connection close.
- `NodeHandle::peer_status` and `status_snapshot` return the latest read-only state/path snapshots published by the owner loop.
- `NodeHandle::link_error_count` returns the monotonic count of link error reports observed by the owner.
- `NodeHandle::shutdown` gracefully closes QUIC, stops the owner loop, and joins its thread.

Timeout expiry is a caller-local wait boundary, never wire cancellation. A timed-out read may already have consumed later bytes inside the transport, so the intended probe pattern is simple: report the deadline, close the connection when available, and do not reuse that timed-out stream or channel. Short-lived probes can alternatively shut down the whole probe node.

The explicit `testkit` feature forwards `lattice-rpc/testkit` and serves the protocol fixtures `test.echo`, `test.stream`, and test channel-id 1 accept-side echo. Production binaries must not enable this feature.

## Runtime design

Complexity stays inside this host brick. `NodeOptions` is the entire construction input: data directory, UDP bind endpoint, and relay endpoint. A nonzero-IP bind endpoint is supplied as the direct local candidate after the socket is bound; wildcard binds supply none.

No interface enumeration exists here. The single owner thread drives `ReliableQuic<LinkHybrid<UdpIo>>`; there is no tokio runtime feature or dependency. Public synchronous helpers use a tiny local polling helper over the transport's bounded tokio synchronization commands.

The owner sleeps at most 10 ms when idle, follows earlier QUIC/link timer deadlines, and never uses a zero-duration busy loop. Accepted transport commands ring a one-slot wake signal, so RPC command processing does not wait for the fixed idle tick. `lattice-reliable-quic` proves deterministically that an accepted command ends the owner's activity sleep. The loopback testkit test checks that ten sequential unary calls and ten sequential channel echoes each answer in order; its per-operation deadlines are hang backstops, not latency bounds.

UDP, peer, stream, and fixture failures are contained to their operation or serving thread. They do not stop the owner loop.

## Pairing and addressing limits

The relay endpoint is mandatory in this PoC API because `NodeOptions` and the hybrid runtime configuration have no relay-less mode. The endpoint's reachability is not validated at construction; direct paths can still be used when connectivity proves them.

Local `[node] chains` remain pairing advertisement payload data in this PoC. The runtime does not install them as local connectivity input, rewrite them, or validate them against `--bind`; callers must keep advertised chains operationally consistent with the socket or external address they intend peers to dial. Configured chains on pinned peers are installed as remote dialing evidence.

## Link errors and testkit fan-out

Ordinary UDP datagram loss is silent and is not counted as a link error. The hybrid link reports persistent receive-side I/O failure after consecutive failures and reports send-side pump failure out-of-band; `link_error_count` increments for each such report, without claiming every send error is permanent. A nonzero count is historical evidence, while continued growth means the failure is still being observed.

The testkit uses one accept thread, one thread per accepted connection, and one thread per accepted call or channel at PoC scale. Fan-out is finite because QUIC caps connection states endpoint-wide at 64, live connections per peer at 2, and concurrent bidirectional streams per connection at 128. If serving-thread creation or handoff fails, the connection is closed or the stream is reset rather than leaving the opener silently hanging.

The identity seed is shared between the Noise hybrid engine and QUIC through a controlled `NodeKey` clone in `lattice-identity`. Both copies are independently zeroized on drop and no unzeroized seed copy is exposed.
