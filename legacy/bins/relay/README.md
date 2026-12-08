# lattice-relay

The public UDP relay: forwards opaque QUIC packets between registered nodes, never decrypts.

## Responsibilities

- Bind one UDP socket and move datagrams between nodes registered with it.
- Keep the key file `--key` names, created on first run. Nothing reads it: a relay has no id (D65). TBD: does the relay still need a key file?
- Draw a fresh 32-byte cookie secret per process, and random tokens, from `/dev/urandom`
  (`docs/architecture/01-transport.md` › Relay rule 19).

Not responsible for:

- Relay decisions. They live in the sans-IO `RelayEngine` (`lattice-relay-proto`); this
  binary only moves bytes (`.rules/architecture.md` rule 3: I/O in adapters and binaries).
- Content. It sees NodeIds, addresses, sizes and timing; never plaintext.
- Sync, identity, or any link beyond `lattice-relay-proto` and `lattice-key`.

## Design

Owner specs: `docs/architecture/01-transport.md` › Relay wire format, and
`docs/architecture/08-infrastructure.md`.

- `serve`: one loop. Each datagram goes to `RelayEngine::handle` with both clocks and a fresh
  token; the output (`Drop`, `Reply`, `Forward`, `Punch`) is sent as is.
- A timer calls `RelayEngine::on_tick` every 1 s to drop expired registrations and nonces.
  Expiry is checked on every datagram too, so the tick only bounds memory (Relay rules 1, 7).
- The receive buffer is 65,535 bytes, so no datagram is cut.
- Registrations use `DEFAULT_TTL` from `lattice-relay-proto`.

## Usage

```text
lattice-relay --key <path> [--listen <addr>] [--status <addr>]
lattice-relay --key /var/lib/lattice-relay/relay.key --listen 0.0.0.0:7400
```

| Input | Effect |
|---|---|
| `--key` | Relay key file (32 bytes, mode 0600). Created on first run. Required. Unused since D65 (TBD above) |
| `--listen` | UDP listen address; default `0.0.0.0:7400` |
| `--status` | HTTP status page listen address. Off unless given (see Status page) |
| `RUST_LOG` | Log filter (`tracing-subscriber`). The start line logs the address |

TBD: should key loading move into `lattice-key` if a third user appears (shared scheme with `latticed`)?

## Status page

Owner: this README. Off unless `--status` is given.

1. The status page is off unless `--status <addr>` is passed. No port opens by default.
2. Bind `--status` to loopback (for example `127.0.0.1:7401`). Loopback is recommended, not enforced.
3. The page is read only. `GET /` and `GET /status` return an HTML table; other paths return 404; other methods return 405.
4. Each row shows: node id, address, registered age, last keepalive age, expires in.
5. The page has no latency column. The relay sees only keepalives; RTT is measured by nodes with Test relay.
6. The page reads a snapshot from the serve loop. It never changes registrations, nonces or cookies.
7. A request head is at most 2048 bytes and must arrive within 5 s. Otherwise the connection is dropped.

## Errors

- Start fails when the socket cannot bind, the key cannot be read or created, or
  `/dev/urandom` cannot be read.
- A receive error on one datagram (an ICMP-driven error on some OSes) is logged at debug and
  skipped: a public relay keeps serving.
- Send errors are logged at debug and dropped; UDP is best effort.

## Invariants

- The key bytes are never logged.
- A wall clock before 1970 reads as 0, so every `REGISTER` is stale (Relay rule 6): fail closed.
