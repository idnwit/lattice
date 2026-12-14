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
- LG-3: A log directory or active log file that cannot be created or opened at start is a startup failure of the component.
- LG-17: The log directory and every log file are owner-only, like the identity key file of PAIR-24.
- LG-18: A log directory or log file that is a symbolic link is refused as a startup failure.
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
- LG-19: A line is at most `LOG_MAX_LINE_BYTES`, including its LF.
- LG-20: An event over that bound has its `fields` values truncated and carries the top-level key `"truncated": true`.
- LG-21: A reader skips an invalid last line of a file, because a crash may leave it partly written.

## Rotation and retention

- LG-9: A component rotates before a line would grow the active file past `LOG_FILE_MAX_BYTES`.
- LG-10: Rotation renames `<component>.<n>.jsonl` to `<component>.<n+1>.jsonl` from oldest to newest, then the active file to `<component>.1.jsonl`.
- LG-11: A rotated file whose index would reach `LOG_MAX_FILES` is deleted.
- LG-12: Retention is count-based only, so one component keeps at most `LOG_FILE_MAX_BYTES × LOG_MAX_FILES` bytes.

## Failure and redaction

- LG-13: A failed log write after start never stops the component.
- LG-14: Logs never contain the identity key or any other key material (PAIR-22).
- LG-22: Logs never contain pairing payload text (PAIR-27), only the peer id it names.
- LG-15: Relay logs never contain forwarded payload bytes, because the relay copies them blind (CX-15).
- LG-16: Logs never contain RPC payload bytes or synchronized state values, because they carry user content.
- LG-25: A deck log directory or active log file unusable at start is a `deck.io` startup failure.

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `LOG_FILE_MAX_BYTES` | largest active or rotated file | code const |
| `LOG_MAX_FILES` | active file plus rotated files kept per component | code const |
| `LOG_MAX_LINE_BYTES` | largest line, LF included | code const |
| `LOG_DEFAULT_LEVEL` | lowest level written | code const |

- LG-23: `LOG_MAX_LINE_BYTES` is smaller than `LOG_FILE_MAX_BYTES`, so every rotated file holds at least one whole line.
- LG-24: `LOG_FILE_MAX_BYTES × LOG_MAX_FILES` is the per-component disk bound that SM-24 requires.

## Open questions

- TBD: how does an operator raise the log level of one component without a rebuild?
- TBD: where does operational log viewing live: a CLI spec, a deck UI spec, or both?
- TBD: how do decks retrieve worker logs remotely (SM-23) after R6?
- TBD: will future node roles require additional log sources?
