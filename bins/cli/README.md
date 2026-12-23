# lattice

Development-only CLI harness for Lattice proof-of-concept relay, node, pairing, and protocol-test probes. It is a thin composition root over `lattice-pairing`, `lattice-node`, and concrete UDP/relay network implementations; product validation and protocol behavior stay in those libraries. This binary explicitly enables the node testkit and must never be reused as a production node.

## Commands

```text
lattice [--data-dir <path>] init --role worker|deck [--chain <chain>]... [--name <name>]
lattice [--data-dir <path>] pair [--no-invite]
lattice [--data-dir <path>] pair add <json>
lattice [--data-dir <path>] config set relay.addr <udp://ip:port|none>
lattice [--data-dir <path>] relay run --listen <socket-addr>
lattice [--data-dir <path>] node run --bind <socket-addr> --relay <socket-addr>
lattice [--data-dir <path>] node probe --relay <socket-addr> --peer <peer-id> status
lattice [--data-dir <path>] node probe --relay <socket-addr> --peer <peer-id> echo <text>
lattice [--data-dir <path>] node probe --relay <socket-addr> --peer <peer-id> stream <count> <chunk-len>
lattice [--data-dir <path>] node probe --relay <socket-addr> --peer <peer-id> channel <count>
lattice --help
lattice --version
```

`pair` asks the running worker for a one-time invite over its control socket, prints the payload (with `secret`) on stdout, and waits until a deck that pasted it is saved, at most 5 minutes; Ctrl-C closes the invite. It exits nonzero with `pair.timeout`, `config.io`, or `node.not_running`. `pair --no-invite` prints the payload without a secret and exits (PAIR-29). Without `--data-dir` or `$LATTICE_DATA_DIR`, `pair` uses `lattice-worker` beside the default directory when only that one holds a worker (PAIR-78).

When `--data-dir` is omitted, commands that read or write node state default to `$LATTICE_DATA_DIR`, then the platform data directory (PAIR-15).

Successful probes print exactly the single result lines specified by `docs/specs/operations/03-dev-cli.md`. `relay run` and `node run` print nothing while serving. `pair add` and `config set` print a restart-required warning after the atomic config write.

`PROBE_TIMEOUT` is 15 seconds: long enough for loopback loss simulation and handshake retries in development runs, short enough for a failing harness invocation to terminate promptly. `relay run` serves on `lattice-relay-udp`'s `UdpRelayLoop`, the same non-busy event loop as the product `lattice-relay` binary, inside a current-thread tokio runtime; it holds no other runtime. The harness has no live reload and serves no control socket.

`node run --relay` registers the node at that relay. `node probe --relay` never registers: it sends through that relay to the pinned peer, and never changes the config (DCLI-3).
