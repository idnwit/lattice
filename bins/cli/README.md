# lattice

Development-only CLI harness for Lattice proof-of-concept relay, node, pairing, and protocol-test probes. It is a thin composition root over `lattice-pairing`, `lattice-node`, and concrete UDP/relay network implementations; product validation and protocol behavior stay in those libraries. This binary explicitly enables the node testkit and must never be reused as a production node.

## Commands

```text
lattice [--data-dir <path>] init --role worker|deck [--chain <chain>]... [--name <name>]
lattice [--data-dir <path>] pair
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

When `--data-dir` is omitted, commands that read or write node state default to `$LATTICE_DATA_DIR`, then the platform data directory (PAIR-15).

Successful probes print exactly the single result lines specified by `docs/specs/operations/03-dev-cli.md`. `relay run` and `node run` print nothing while serving. `pair add` and `config set` print a restart-required warning after the atomic config write.

`PROBE_TIMEOUT` is 15 seconds: long enough for loopback loss simulation and relay registration in development runs, short enough for a failing harness invocation to terminate promptly. `relay run` serves on `lattice-relay-udp`'s `UdpRelayLoop`, the same non-busy event loop as the product `lattice-relay` binary, inside a current-thread tokio runtime; it holds no other runtime. The harness has no live reload or control socket.
