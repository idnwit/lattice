# lattice-control

The worker control socket codec and the worker config model. Sans-IO.

## Responsibilities

- Encodes and decodes the control socket: one [`Request`] from the CLI, one [`Reply`] from
  `latticed` ([`encode_request`], [`RequestReader`], [`encode_reply`], [`ReplyReader`]).
- Parses and edits `config.toml` ([`ConfigFile`], [`Key`]) and hashes it for `ConfigReplace`
  ([`file_hash`]).
- Resolves each key by precedence: flag > env > file > default ([`Layers`], [`Resolved`]).
- Models the home relay and its id pin ([`RelayAddr`], [`RelayPlan`], [`RelayId`], [`Pin`]).
- Names where the socket and the file live ([`SOCKET_FILE`], [`CONFIG_ENV`], [`config_path`]).

Shared by `latticed`, which serves the socket and owns `config.toml`, and the `lattice` CLI,
which sends one request, or writes the file itself while no daemon runs.

Not responsible for:

- Socket I/O: it lives in the binaries.
- The `worker/` dir lock and atomic writes: they live in `lattice-files`.

## Design

Owner specs: `docs/specs/11-control-socket.md` (socket, messages, limits) and
`docs/specs/10-settings.md` › Worker config (`config.toml`, precedence, relay pin).

| Item | Role |
|---|---|
| [`ConfigFile`], [`Key`], [`ConfigError`] | The file, its keys, and the error codes. |
| [`Layers`], [`Resolved`], [`Entry`], [`Source`] | Flag > env > file > default. |
| [`RelayAddr`], [`RelayPlan`], [`RelayId`], [`Pin`] | The home relay and its id pin. |
| [`Request`], [`Reply`], [`RequestReader`], [`ReplyReader`] | One request, one reply. |
| [`SOCKET_FILE`], [`CONFIG_ENV`], [`config_path`] | Where the socket and the file live. |

The CLI sends the version byte [`CONTROL_VERSION`] first. [`Request`] and [`Reply`] variant
order is the wire tag: append only.

## Usage

```rust
use lattice_control::{ConfigFile, Key, Layers, RelayPlan, Source};

let mut file = ConfigFile::parse("[relay]\naddr = \"udp://relay.example.com:7400\"\n")?;
file.set(Key::Name, "build-01")?;
let resolved = Layers::new("host".to_owned())
    .env(Key::RelayAddr, "none")?
    .resolve(&file);
assert_eq!(resolved.entry(Key::RelayAddr).map(|e| e.source()), Some(Source::Env));
assert_eq!(*resolved.relay(), RelayPlan::None);
# Ok::<(), lattice_control::ConfigError>(())
```

## Errors

- [`ConfigError`]: `config.parse`, `config.unknown_key`, `config.invalid_value`,
  `config.conflict` (`ConfigReplace` base hash no longer matches), `config.io`
  ([`ConfigError::code`]). Its `Display` is one line: the code, the key, and for an invalid
  value the form it expects (`config.invalid_value: listen.addr: expected <ip>:<port>`).
- [`Reply::Failed`] holds only the code; its encoding is pinned. The CLI adds the detail.
- [`ControlError`]: `control.too_long` (body above [`MAX_CONTROL_FRAME`]) and
  `control.malformed`. On error, [`encode_request`] leaves `out` unchanged.
