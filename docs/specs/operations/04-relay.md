# Relay binary

Status: draft
Owns: the `lattice-relay` binary: its command line, bounds, event loop, exit behavior, logs, and container image.
Composes [../core/01-connectivity-relay.md](../core/01-connectivity-relay.md) and [../core/06-system-model.md](../core/06-system-model.md); it does not redefine the relay protocol.

Abstract: `lattice-relay` is the product relay binary named in the install table of [01-install-update.md](01-install-update.md). It serves the relay protocol of [../core/01-connectivity-relay.md](../core/01-connectivity-relay.md) on one UDP socket with memory-only, bounded state. It has no config file, no data dir, and no identity. It replaces the development-only `lattice relay run` of [03-dev-cli.md](03-dev-cli.md) for product and compose use.

## Command line

| Command | Effect |
|---|---|
| `lattice-relay --listen <socket-addr> [--log-dir <path>]` | serves the relay until a stop signal or a fatal failure |
| `lattice-relay --version` | prints `lattice-relay <build version>` per IU-13 and exits zero |
| `lattice-relay --help` | prints usage help and exits zero |

- RB-1: `<socket-addr>` follows DCLI-1 of [03-dev-cli.md](03-dev-cli.md): an IP-literal UDP socket address with a nonzero port.
- RB-2: `--listen` is required.
- RB-3: `--log-dir` names the log directory of [02-logs.md](02-logs.md), and the relay never derives one from a data dir.
- RB-4: Without `--log-dir`, the relay writes the JSON lines of [02-logs.md](02-logs.md) to stdout, keeping stderr for exit lines and log write-failure notices (RB-20).
- RB-5: The relay reads no config file and no environment variable.

## State and bounds

- RB-6: All relay state is in memory, so a restart drops every registration and pending challenge.
- RB-7: Nodes recover from a relay restart by re-registering per CX-62 of [../core/01-connectivity-relay.md](../core/01-connectivity-relay.md).
- RB-8: The relay refuses a new registration or challenge at its bound rather than evicting a live one.
- RB-9: `RELAY_MAX_PAYLOAD_BYTES` is at least `MAX_DATAGRAM` of [../core/01-connectivity.md](../core/01-connectivity.md), so every connectivity datagram fits one forward.

| Constant | Meaning | Value |
|---|---|---|
| `RELAY_MAX_REGISTRATIONS` | largest count of live registrations | code const |
| `RELAY_MAX_PENDING_CHALLENGES` | largest count of pending connect challenges (CX-50) | code const |
| `RELAY_MAX_PAYLOAD_BYTES` | largest payload copied through one forward | code const |
| `RELAY_MAX_DISCOVERY_TARGETS` | largest target count of one discovery request | code const |
| `RELAY_REGISTRATION_TTL` | registration lifetime extended by each valid refresh | code const |
| `RELAY_CHALLENGE_TTL` | pending-challenge lifetime (CX-50) | code const |

- RB-10: `RELAY_REGISTRATION_TTL` exceeds `RELAY_KEEPALIVE` of [../core/01-connectivity.md](../core/01-connectivity.md), so a refreshing node never expires.

## Event loop

- RB-11: The relay blocks until a datagram arrives or the earliest registration or challenge expiry is due.
- RB-12: The relay never polls on a fixed tick and never wakes without a datagram or a due expiry.
- RB-13: One malformed or refused datagram affects only its own request, never the loop.

## Exit behavior

- RB-14: Failures write `<code>: <message>` followed by LF to stderr and exit nonzero, per DCLI-19 of [03-dev-cli.md](03-dev-cli.md).
- RB-15: `SIGINT` or `SIGTERM` ends the relay with exit status zero after it flushes its log.
- RB-16: With `--log-dir`, the relay prints nothing to stdout while it runs.
- RB-19: A log directory or log file that cannot be created or opened at start is a `relay.io` startup failure.
- RB-20: A log write failure after start follows LG-13 of [02-logs.md](02-logs.md) and never stops the relay.

| Code | Meaning |
|---|---|
| `relay.usage` | argument grammar or value errors |
| `relay.bind` | the listen socket cannot be bound |
| `relay.io` | log directory or log file unusable at start, or socket or operating-system entropy failure |

## Logs

- RB-17: The relay logs start, stop, and each fatal failure at `INFO` or above.
- RB-18: Per-datagram and per-refusal events are `DEBUG` or lower, so `INFO` volume stays independent of traffic.

## Container image

`ghcr.io/idnwit/lattice-relay` serves `linux/amd64` and `linux/arm64`.

| Tag | Moves |
|---|---|
| `dev` | with the `dev` release |
| `X.Y.Z` | never |
| `latest` | with each new version |

- RB-21: The image holds only the published static binary, under IU-46 and IU-53 of [01-install-update.md](01-install-update.md).
- RB-22: Without arguments, the image listens on UDP port 7000 on every IPv4 address of its container.
- RB-23: The image runs as an unprivileged user and needs no volume (RB-6).

## Open questions

- TBD: does a relay have its own keypair identity, or none by design? (SM open question)
- TBD: what is the relay rate-limit policy beyond these bounds? (connectivity open question)
