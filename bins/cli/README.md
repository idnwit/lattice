# lattice

The `lattice` CLI on a worker: pair with a deck, and show or change the worker config.

## Responsibilities

- `lattice add-deck`: read an invite code from stdin and send one `AddDeck` to the running
  `latticed` over its control socket. The daemon pairs (D53; `docs/specs/01-pairing.md` › CLI
  rules 1–3; `docs/specs/11-control-socket.md`).
- `lattice config list|get|set|reset|edit`: the worker config (`docs/specs/10-settings.md` ›
  CLI, rules 41–46).

Not responsible for:

- Pairing itself, or any relay registration. `latticed` dials the deck on its own transport.
- The deck. It runs on workers only; the deck is GUI-only (`docs/specs/01-pairing.md` › CLI).

## Design

- Every command sends one request over `<data dir>/worker/latticed.sock` and reads one reply.
- `add_deck`: the code is a secret. It is read from stdin only, never from `argv`, and never
  printed or logged. On a tty the prompt is `Invite code:`. The CLI decodes the invite first and
  prints the deck's short id and contact.
- `config`: with `latticed` running, the daemon answers. With no daemon, `list` and `get` read
  the file and the environment (flags not shown); `set`, `reset` and `edit` take the `worker/`
  lock and write the file atomically themselves (rule 34).
- `config set relay.addr` prints a re-pair warning when the relay `host:port` changes, or a
  relay becomes `none` or the reverse (rule 43).
- `config edit` edits a private copy in `$EDITOR`. The file is replaced only if its hash did
  not change meanwhile (rule 45).

## Usage

```text
echo <code> | lattice add-deck [--name <worker name>]
lattice config list
lattice config get relay.addr
lattice config set relay.addr udp://relay.example.com:7400
lattice config reset relay.addr
lattice config edit
```

`--name` defaults to `name` in `config.toml`, else the host name. Keys: `relay.addr`,
`relay.id`, `relay.pinned_for`, `listen.addr`, `name`.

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
error: config.invalid_value: relay.addr: expected none or udp://[<relay id>@]<host>:<port>, host in lower case
error: config.invalid_value: listen.addr: expected <ip>:<port>
```


- `pair.invalid_code`, `pair.denied`, `pair.timeout`: the invite or the deck refused, with a hint.
- `worker.not_running`: `add-deck` needs a running `latticed`.
- `worker.busy`: `latticed` closed with no reply, or another process holds the `worker/` lock.
- `control.timeout`: no reply within 20 s (`docs/specs/11-control-socket.md` › rules 12–13).
- `config.*` (`config.unknown_key`, `config.invalid_value`, `config.conflict`, ...): a refused
  config change, with the key and the expected form (`docs/specs/10-settings.md` › rule 46).
  The daemon's `Failed{code}` holds only the code, so the CLI explains it from the request it
  sent and the file on disk, in the daemon's order (key, file, value). A file error names its
  path. A refused `edit` keeps the old file.
