# lattice

The `lattice` CLI on a worker: open a pairing for a deck, and show or change the worker config.

## Responsibilities

- `lattice pair`: send one `Pair` to the running `latticed` over its control socket and print
  the connect info it answers. The daemon opens the pairing and serves the deck (D53, D66;
  `docs/specs/core/01-connectivity.md` › CLI rules 1–2; `docs/specs/core/00-system-model.md`).
- `lattice config list|get|set|reset|edit`: the worker config (`docs/specs/features/settings.md` ›
  CLI, rules 41–46).

Not responsible for:

- Pairing itself, or any relay registration. `latticed` serves the deck that pastes the connect info.
- The deck. It runs on workers only; the deck is GUI-only (`docs/specs/core/01-connectivity.md` › CLI).

## Design

- Every command sends one request over `<data dir>/worker/latticed.sock` and reads one reply.
- `pair`: the connect info holds the pair-key, a one-time secret. The CLI prints it on stdout
  only, never logs it, and exits at once. The pairing stays open until its TTL (300 s).
- `config`: with `latticed` running, the daemon answers. With no daemon, `list` and `get` read
  the file and the environment (flags not shown); `set`, `reset` and `edit` take the `worker/`
  lock and write the file atomically themselves (rule 34).
- `config set relay.addr` prints a re-pair warning when the relay `host:port` changes, or a
  relay becomes `none` or the reverse (rule 43).
- `config edit` edits a private copy in `$EDITOR`. The file is replaced only if its hash did
  not change meanwhile (rule 45).

## Usage

```text
lattice pair [--name <worker name>]
lattice config list
lattice config get relay.addr
lattice config set relay.addr udp://relay.example.com:7400
lattice config reset relay.addr
lattice config edit
```

`--name` defaults to `name` in `config.toml`, else the host name. Keys: `relay.addr`,
`listen.addr`, `name`.

| Env var | Effect |
|---|---|
| `LATTICE_DATA_DIR` | Data dir; else `~/Library/Application Support/lattice` (macOS), `$XDG_DATA_HOME/lattice`, or `~/.local/share/lattice` |
| `LATTICE_CONFIG` | Path of `config.toml` instead of `worker/config.toml` |
| `LATTICE_RELAY` | The env layer of `relay.addr` when no daemon answers |
| `EDITOR` | Editor for `config edit`; default `vi`. Run through `sh -c`, so arguments work |
| `RUST_LOG` | Log filter (`tracing-subscriber`) |

## Errors

A failure exits 1 and prints one line on stderr, `error: <code>: <detail>`:

```text
error: config.unknown_key: foo.bar
error: config.invalid_value: relay.addr: expected none or udp://<host>:<port>, host in lower case
error: config.invalid_value: listen.addr: expected <ip>:<port>
```


- `pair.timeout`, `relay.timeout`, ...: `latticed` could not open a pairing, with a hint.
- `worker.not_running`: `pair` needs a running `latticed`.
- `worker.busy`: `latticed` closed with no reply, or another process holds the `worker/` lock.
- `control.timeout`: no reply within 20 s (`docs/specs/core/00-system-model.md` › rules 12–13).
- `config.*` (`config.unknown_key`, `config.invalid_value`, `config.conflict`, ...): a refused
  config change, with the key and the expected form (`docs/specs/features/settings.md` › rule 46).
  The daemon's `Failed{code}` holds only the code, so the CLI explains it from the request it
  sent and the file on disk, in the daemon's order (key, file, value). A file error names its
  path. A refused `edit` keeps the old file.
