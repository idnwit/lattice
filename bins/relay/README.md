# lattice-relay

The product relay binary of `docs/specs/operations/04-relay.md`: the authenticated relay protocol of `docs/specs/core/01-connectivity-relay.md` on one UDP socket, with memory-only bounded state, no config file, no data dir, and no identity. It is a thin composition root: `lattice-relay-proto`'s engine with `lattice-link-crypto`'s ed25519 `relay_proof_decision` and operating-system nonce entropy, served by `lattice-relay-udp`'s `UdpRelayLoop`, the same loop as the development `lattice relay run`, with logs from `lattice-log`.

```text
lattice-relay --listen <socket-addr> [--log-dir <path>]
lattice-relay --version
lattice-relay --help
```

## Behavior

- `--listen` is required and takes an IP-literal UDP socket address with a nonzero port (RB-1, RB-2). Standard `--help` / `-h` and `--version` / `-V` flags are supported; there is no config file and no environment variable (RB-5).
- With `--log-dir`, JSON lines go to `<path>/lattice-relay.jsonl` with rotation (02-logs.md) and nothing is printed to stdout (RB-16). Without it, the same JSON lines go to stdout (RB-4).
- The loop sleeps until a datagram arrives or the earliest registration or challenge expiry is due, never on a tick (RB-11, RB-12). A malformed or refused datagram, or a send that fails for one destination, affects only its own request (RB-13).
- `SIGINT` or `SIGTERM` logs `relay stopping` and `relay stopped`, flushes the log, and exits zero (RB-15).
- Failures write one `<code>: <message>` line to stderr and exit nonzero (RB-14): `relay.usage` for argument errors, `relay.bind` when the socket cannot be bound, and `relay.io` for an unusable log directory or file at start (RB-19), a runtime, signal, or socket failure, or missing entropy. A log write failure after start is reported once on stderr by `lattice-log` and never stops the relay (RB-20, LG-13).

## Container image

`Dockerfile` packs the released static binary into `ghcr.io/idnwit/lattice-relay` (RB-21 to RB-23). `platform-builds.yml` builds and publishes it.

## Bounds

`src/bounds.rs` names the Constants table of 04-relay.md as code constants: `RELAY_MAX_REGISTRATIONS` and `RELAY_MAX_PENDING_CHALLENGES` (1024 each, refused at the bound, RB-8), `RELAY_MAX_PAYLOAD_BYTES` (64 KiB, at least `MAX_DATAGRAM`, RB-9), `RELAY_MAX_DISCOVERY_TARGETS` (1: one `Discover` frame names one target), `RELAY_REGISTRATION_TTL` (75 s, above `RELAY_KEEPALIVE`, RB-10), and `RELAY_CHALLENGE_TTL` (10 s). RB-9 and RB-10 are compile-time checks. The start line logs every bound.

## Logs

Start, stop, and fatal failures are `INFO` or above (RB-17). Per-datagram and per-refusal events are `DEBUG` and below the default level (RB-18). No line carries payload bytes or keys (LG-14, LG-15): a dropped datagram logs only its source, length, and error class.
