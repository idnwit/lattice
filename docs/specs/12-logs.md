# 12 — Logs

Status: draft
Owns: where a node writes its log files, their line format, size, rotation and retention.

## Summary

Each node writes one rotating log file per source to its data dir. The file is the source for the
log viewer apps (Logs desktop, CLI and mobile artboards). Viewing UI is out of scope here.

## Behavior

1. A node writes its log lines to `<data dir>/logs/<source>.log` (proposed). Sources: `app`, `worker`, `proc`.
2. `app` is the deck. `worker` is `latticed`. `proc` is `latticed-proc`.
3. A node writes at level `info` and above to its file (proposed). `RUST_LOG` still controls stderr.
4. Each line is one event: `time level source module message`, separated by single spaces (proposed).
5. `time` is UTC, RFC 3339 with milliseconds and a `Z` suffix, for example `2026-12-04T09:15:02.418Z`.
6. `level` is one of `error`, `warn`, `info`, `debug`, `trace`, padded to five columns (proposed).
7. `source` is the source name from rule 1. `module` is the Rust module path of the event target.
8. `message` is the event message, then `key=value` fields in the order the code records them.
9. A file holds at most 12 MB (proposed). The next line that would pass the limit starts a new file.
10. On rotation the full file is renamed to `<source>-<unix milliseconds>.log` in the same dir (proposed).
11. Rotated files whose name time is older than 7 days are deleted (proposed). Deletion runs at each rotation and at start.
12. A log line never holds a pairing code, session key, content key or payload bytes (`engineering.md` › Security).
13. A failed log write drops that line and the node keeps running (proposed). Stderr still gets the line.

## Decision: `latticed-proc` writes its own file

Decision (proc logs, 2026-12-04): `latticed-proc` writes `<data dir>/logs/proc.log` itself.
Reason: `latticed-proc` is a separate process. `latticed` cannot write its events to its file.

1. `latticed-proc` resolves the data dir as `latticed` does: `$LATTICE_DATA_DIR`, else the OS data dir (01-pairing.md › Files).
2. Its file level is `info`. It writes only `error`, `warn` and `info` lines.
3. It uses `std` only. It adds no `tracing` crate (`scripts/check-proc-deps.sh`).
4. It writes rules 4–13 as `latticed` does, with `source` `proc`. Its `module` is `module_path!()` of the call site.
5. Its stderr output does not change. Each file line sits next to an existing `eprintln!` or is a start line.
6. It logs the start (`start version=<build version>`), the child-subreaper, resume and upgrade failures, and a client that lost its last replies. It never logs key bytes or payload.
7. Its file logic does not change process behaviour, IPC, state files or upgrade logic.

Proc copy note: `bins/latticed-proc/src/log.rs` copies the pure functions of `bins/latticed/src/logs.rs`: the level, the line prefix, `rfc3339_millis`, the size rotation and the prune. A shared crate needs a brickie design change, not approved. Keep the two copies in sync.

## States / data

| Name | Value | Note |
|---|---|---|
| Source | `app`, `worker`, `proc` | Rule 1–2 |
| Level | `error`, `warn`, `info`, `debug`, `trace` | Rule 6. Most severe first |
| Max file size | 12 MB | Rule 9 (proposed) |
| Retention | 7 days | Rule 11 (proposed) |
| Default file level | `info` | Rule 3 (proposed) |

## UI

Pattern and artboards: Logs desktop, Logs CLI and Logs mobile on the design canvas
(https://claude.ai/artifact/XgswugNGzHbdYaWjpYDDhe). Not specified here.

## Open questions

- TBD: exact log file location per platform (macOS and Linux data dir paths). `proc` writes to `<data dir>/logs/proc.log` (see Decision above).
- TBD: does Copy in the log viewer redact node ids?
- TBD: `lattice logs` CLI command: which flags and their defaults?
