# Development CLI harness

Status: draft
Owns: the proof-of-concept `lattice` development commands that operate relay and protocol test nodes.
Composes [../core/07-pairing.md](../core/07-pairing.md), [../core/03-rpc.md](../core/03-rpc.md), and [../core/08-rpc-testkit.md](../core/08-rpc-testkit.md); it does not redefine their wire, pairing, or fixture contracts.

Abstract: the development CLI is a test harness, not a product node or service manager. It starts one relay or one protocol test node per process and drives test RPC traffic from short-lived probe processes. Pairing subcommands remain owned by 07-pairing; this file owns relay, node, probe, output, lifecycle, and harness test behavior.

## Commands

Every command accepts the global `--data-dir <path>` before the subcommand; precedence and exact-path semantics are PAIR-15 (omitted `--data-dir` defaults to `$LATTICE_DATA_DIR`, then the platform path). `--help` and `--version` print usage or version output and exit zero.

| Command | Effect |
|---|---|
| `lattice relay run --listen <socket-addr>` | serves one authenticated relay until the process exits |
| `lattice node run --bind <socket-addr> --relay <socket-addr>` | loads config and identity, then serves one protocol test node until the process exits |
| `lattice node probe --relay <socket-addr> --peer <peer-id> <verb>` | starts a short-lived node, connects to the peer, runs one probe verb, prints one result line, and exits |

- DCLI-1: `<socket-addr>` is an IP-literal UDP socket address, never a DNS name; `--listen` and `--bind` must use a nonzero port, while probe sockets bind an ephemeral loopback port.
- DCLI-2: `--peer` is a bare canonical `peer_id` text encoding, not `peer_id@chain`, and is checked as a connectivity identity before use.
- DCLI-3: `--relay` configures only the local relay client endpoint; it never mutates configured `[node] chains` or `[[peers]] addresses`, and the node eagerly establishes and maintains relay registration before serving peer traffic.
- DCLI-4: A nonzero-IP `--bind` address is supplied as the node's direct local candidate; wildcard bind addresses supply no direct candidate beyond connectivity's relay-observed endpoint.
- DCLI-5: `node run` requires an existing valid config, snapshots it at startup, installs every startup pin before peer payload flows, and never reloads pairing changes.
- DCLI-6: `node probe` requires an existing valid config, uses its identity and pinned set, and the named `--peer` must already be pinned; it installs that peer before connecting.
- DCLI-7: Identity creation follows PAIR-24 on first use; corrupt config or identity is fatal startup failure.
- DCLI-8: Sharing one data dir between live harness processes is caller error; the proof-of-concept harness has no lock or control socket.
- DCLI-9: The development `lattice` binary is explicit test-only mode under RT-1 and serves only the RT fixtures plus channel echo; production node binaries must not reuse it.

## Serving behavior

- DCLI-10: `node run` accepts every pinned peer connection, installs `test.echo` and `test.stream`, resets unknown methods, and echoes test-channel messages per RT-13 and RT-14.
- DCLI-11: Accepted connections and streams are dispatched independently within the reliable transport's existing bounds; one stream failure does not stop the node.
- DCLI-12: Ordinary UDP loss, peer loss, and individual stream failure are transient; process-fatal runtime I/O errors follow the failure output rules.

## Probe verbs

| Verb | Success behavior |
|---|---|
| `status` | connects to the peer, waits until state is not `connecting` or the invocation deadline expires, then prints the current state/path even when still connecting |
| `echo <text>` | calls `test.echo` with the UTF-8 bytes of exactly one argv `text` and requires `Ok` with an exact echo |
| `stream <count> <chunk-len>` | calls `test.stream` and verifies metadata, length, deterministic chunk bytes, and exact finish |
| `channel <count>` | opens test channel-id 1, sends `count` probe messages, finishes, and verifies exactly their ordered echoes then end-of-stream |

- DCLI-13: `echo` text may be empty and is at most 4096 bytes; larger input is a usage error rather than fixture traffic.
- DCLI-14: `stream` arguments are decimal u32 values within RT-7 bounds; invalid values are usage errors rather than fixture traffic.
- DCLI-15: `channel` count is decimal `1..=64`; message indexes are zero-based `0..count-1`, and message `i` is the postcard string `probe/<i>`.
- DCLI-16: The channel probe writes all messages, finishes its send direction, then reads until end-of-stream; reset or mid-frame finish is `cli.protocol`, while a clean sequence with missing, wrong, extra, or truncated echo bytes is `cli.verify`.
- DCLI-17: One monotonic invocation deadline covers connect plus the selected verb.
  - Except for the diagnostic report of `status`, expiry is `cli.timeout` unless a deterministic failure was already observed.
  - A lower-layer connect failure returned before expiry maps to `cli.connect`; an operation still pending at expiry maps to `cli.timeout`.


## Output and failure

Successful probes write exactly one LF-terminated line to stdout:

| Verb | Line |
|---|---|
| `status` | `ok status <connecting\|up\|stalled\|lost\|none> <direct\|relayed\|none>` |
| `echo` | `ok echo <byte-len>` |
| `stream` | `ok stream <byte-len>` |
| `channel` | `ok channel <message-count>` |

- DCLI-18: Status uses state `none` when connectivity exposes no runtime state and path `none` when it exposes no selected path; no extra field or diagnostic may appear on success stdout.
- DCLI-19: Failures write `<code>: <message>` followed by LF to stderr and exit nonzero; success exits zero.
- DCLI-20: Harness error codes are exactly `cli.usage`, `cli.config`, `cli.connect`, `cli.timeout`, `cli.protocol`, `cli.verify`, and `cli.io`; node startup config or identity failures pass through the stable PAIR classes when one exists, and pairing subcommands keep the PAIR error classes.
- DCLI-21: `cli.usage` covers argument grammar and bounds, `cli.config` covers missing/invalid pairing config or absent peer pin, `cli.connect` covers transport connect failure, `cli.protocol` covers fixture error responses and stream resets, and `cli.verify` covers well-formed but wrong data.
- DCLI-22: `relay run` and `node run` print no success output while running; startup or process-fatal runtime failures follow DCLI-19 through DCLI-21.

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `PROBE_TIMEOUT` | whole probe invocation deadline | code const |
| `MAX_CHANNEL_MESSAGES` | maximum channel probe count | 64 |

## Open questions

- TBD: whether the development CLI later grows a local control interface for live nodes; none exists in this harness.
