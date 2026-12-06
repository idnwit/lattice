# latticed

The upgradable worker daemon: composition root of the worker host, QUIC and the package loader.

## Responsibilities

- Load or create the node key and bind QUIC: at the home relay, or direct on `0.0.0.0:7441`
  with relay `none`.
- Connect to `latticed-proc` and run the worker host (`lattice-worker`) over it.
- Admit only decks in the allowlist `worker/decks` (`docs/specs/core/01-connectivity.md` › rules 12–15).
  The file is followed, and a removed deck's connections close.
- Pair: `lattice pair` sends `Pair` on the control socket; this process opens a pairing and
  answers connect info, then serves the deck that connects with it (D66;
  `docs/specs/core/01-connectivity.md` › rules 1–11a).
- Load app packages (D44): verify a package a deck sends, compile its runner (`lattice-wasm`),
  and cache it in `<data dir>/worker/packages/<hash>.lpkg` so restore finds it after a restart.
- Own `config.toml` while it runs and serve the control socket (`docs/specs/features/settings.md`,
  `docs/specs/core/00-system-model.md`).

Not responsible for:

- Processes, PTYs and journals. They live in `latticed-proc`, so a restart never kills
  processes; runners rebuild from its journals.
- Any app. The worker ships no app (D44).
- The CLI. `lattice` talks to this process over the control socket.

## Design

Owner spec: `docs/architecture/04-worker.md` › `latticed`. Start order (`docs/specs/core/00-system-model.md` › rule 1):

1. Lock `worker/`: one `latticed` per data dir, held for the whole life of the process.
   Remove leftover temporary files, load `config.toml` (an invalid file fails the start,
   `docs/specs/features/settings.md` › rule 36), and start the worker-files owner with the lock.
2. Load the node key.
3. Serve the control socket `worker/latticed.sock`.
4. Connect to `latticed-proc`.
5. Bind QUIC at the configured home relay, or direct. Pairing is served from here on.
6. Install the cached packages.
7. Serve until the transport closes.

Files (`docs/specs/core/01-connectivity.md` › Files): `<data dir>/worker/{node.key, decks, packages/,
config.toml, latticed.sock}`. One worker-files thread (`files`) owns `config.toml` and the
writes of `worker/decks`; others send it commands (`docs/specs/features/settings.md` › rule 34).

Modules: `config` (the config store), `control` (the socket), `files` (the owner thread),
`packages` (the cache), `pair` (`Pair`), `relay` (live relay changes),
`runtime` (the private runtime dir).

## Usage

```text
latticed [--listen <addr>] [--relay <udp://host:port | none>] [--proc-sock <path>]
```

| Input | Effect |
|---|---|
| `--listen` | UDP listen address (`listen.addr`; default `0.0.0.0:7441`) |
| `--relay` | Home relay (`relay.addr`); beats `$LATTICE_RELAY` and the config file |
| `--proc-sock` | `latticed-proc` socket; default `$LATTICE_PROC_SOCK`, else `proc.sock` in the runtime dir |
| `LATTICE_DATA_DIR` | Data dir; else `~/Library/Application Support/lattice` (macOS), `$XDG_DATA_HOME/lattice`, or `~/.local/share/lattice` |
| `LATTICE_RELAY` | Home relay, below `--relay` (`docs/specs/features/settings.md` › rule 33) |
| `LATTICE_CONFIG` | Path of `config.toml` instead of `worker/config.toml` |
| `XDG_RUNTIME_DIR`, `TMPDIR` | Runtime dir: `$XDG_RUNTIME_DIR/lattice`, else `$TMPDIR/lattice-<uid>`, else `/tmp/lattice-<uid>` |
| `RUST_LOG` | Log filter (`tracing-subscriber`) |

```text
latticed-proc &
latticed --relay none --listen 0.0.0.0:7441
```

## Errors

Start fails with a coded message:

- `worker.already_running`: another `latticed` holds the `worker/` lock.
- `worker.bad_key`: `node.key` is not 32 bytes. The file is never overwritten.
- `config.invalid_value`: a bad flag or `$LATTICE_RELAY`. An invalid config file also fails the start (rule 36).
- `no latticed-proc at <path>`: start `latticed-proc` first.
- The runtime dir is refused unless it is a dir owned by this uid with mode 0700.
- `worker.files_ended`: the worker-files thread ended; `latticed` exits so the service manager restarts it.
