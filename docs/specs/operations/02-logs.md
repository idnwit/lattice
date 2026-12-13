# Logs

Status: draft
Owns: the local log file contract: location, line format, rotation, retention, and redaction.
Composes `../core/06-system-model.md`; it must not redefine its semantics.

Abstract: [../core/06-system-model.md](../core/06-system-model.md) SM-22 to SM-24 require structured logs that persist locally, survive restart, and stay bounded. This spec owns how every node component meets that on disk: JSON lines under one log directory, size-based rotation, and count-based retention. Operational viewing and remote retrieval have no spec yet; R6 needs local logs only (POC-DECISIONS O3).

```mermaid
flowchart LR
    event["log event"] --> active["&lt;component&gt;.jsonl"]
    active -->|"next line would pass LOG_FILE_MAX_BYTES"| r1["&lt;component&gt;.1.jsonl"]
    r1 --> rn["… &lt;component&gt;.&lt;LOG_MAX_FILES − 1&gt;.jsonl"]
    rn -->|oldest| gone["deleted"]
```

## Location

| Component | Log directory |
|---|---|
| `latticed` | `<data_dir>/logs/` |
| `latticed-proc` | `<data_dir>/logs/` |
| deck | `<data_dir>/logs/` |
| `lattice-relay` | the explicit `--log-dir` of [04-relay.md](04-relay.md) |

`<data_dir>` is the data dir of PAIR-15 in [../core/07-pairing-config.md](../core/07-pairing-config.md).

- LG-1: Each component writes only its own files, named after its binary as `<component>.jsonl`.
- LG-2: A component creates its log directory at start when it is absent.
- LG-3: A log directory that cannot be created or written is a startup failure of the component.
- LG-4: A restarted component appends to its existing active file, so logs before the restart stay readable.

## Line format

- LG-5: Every line is one JSON object followed by LF, and no object spans lines.
- LG-6: Every object carries `timestamp`, `level`, `target`, and `fields`.

| Key | Type | Rule |
|---|---|---|
| `timestamp` | string | RFC 3339 UTC wall-clock time with fractional seconds |
| `level` | string | exactly one of `ERROR`, `WARN`, `INFO`, `DEBUG`, `TRACE` |
| `target` | string | the emitting module path |
| `fields` | object | structured event fields; `message` holds the human-readable text |

- LG-7: Extra top-level keys are allowed, and readers ignore unknown keys.
- LG-8: A component writes events at `LOG_DEFAULT_LEVEL` and above.

## Rotation and retention

- LG-9: A component rotates before a line would grow the active file past `LOG_FILE_MAX_BYTES`.
- LG-10: Rotation renames `<component>.<n>.jsonl` to `<component>.<n+1>.jsonl` from oldest to newest, then the active file to `<component>.1.jsonl`.
- LG-11: A rotated file whose index would reach `LOG_MAX_FILES` is deleted.
- LG-12: Retention is count-based only, so one component keeps at most `LOG_FILE_MAX_BYTES × LOG_MAX_FILES` bytes.

## Failure and redaction

- LG-13: A failed log write after start never stops the component.
- LG-14: Logs never contain the identity key or any secret key material (PAIR-22).
- LG-15: Relay logs never contain forwarded payload bytes, because the relay copies them blind (CX-15).
- LG-16: Logs never contain RPC payload bytes or synchronized state values, because they carry user content.

## Constants

| Constant | Meaning | Value | Justification |
|---|---|---|---|
| `LOG_FILE_MAX_BYTES` | largest active or rotated file | 8 MiB (8388608) | small enough to open in an editor, large enough for hours of `INFO` events |
| `LOG_MAX_FILES` | active file plus rotated files kept per component | 8 | bounds disk use at 64 MiB per component while keeping several restarts of history |
| `LOG_DEFAULT_LEVEL` | lowest level written | `INFO` | `DEBUG` and `TRACE` volume would rotate crash context away |

## Open questions

- TBD: how does an operator raise the log level of one component without a rebuild?
- TBD: where does operational log viewing live: a CLI spec, a deck UI spec, or both?
- TBD: how do decks retrieve worker logs remotely (SM-23) after R6?
- TBD: will future node roles require additional log sources?
