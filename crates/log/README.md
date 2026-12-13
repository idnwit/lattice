# lattice-log

Local structured logging for the relay, the worker (`latticed`), and the deck: one process-wide `tracing` subscriber that writes JSON lines to a rotating file, or to stdout. It implements the local log file contract of `docs/specs/operations/02-logs.md` (LG-1 to LG-24) for SM-22 and SM-24. No network.

```rust,no_run
use lattice_log::{LOG_DIR_NAME, Stderr, init};
use std::path::Path;

fn main() -> Result<(), lattice_log::InitError> {
    let data_dir = Path::new("/var/lib/lattice");
    // Hold the guard until exit: dropping it flushes and stops the writer.
    let _log = init(&data_dir.join(LOG_DIR_NAME), "latticed", Stderr::Human)?;
    tracing::info!(peers = 2, "worker started");
    Ok(())
}
```

## Format

Events at `LOG_DEFAULT_LEVEL` (`INFO`) and above are written (LG-8). Each line is one JSON object and an LF (LG-5) from `tracing-subscriber`'s JSON formatter: `timestamp` (RFC 3339 UTC with fractional seconds), `level`, `target`, and `fields`, whose `message` holds the text (LG-6). Span data is not written. `Stderr::Human` adds a synchronous plain-text copy on stderr for development.

A line is at most `LOG_MAX_LINE_BYTES`, LF included (LG-19). A larger event keeps its keys: every string in `fields` is cut to the longest common length that fits, and the line gets `"truncated": true` (LG-20).

## Bounds

Code constants in `src/limits.rs`, named as in the spec's Constants table: `LOG_FILE_MAX_BYTES` (8 MiB), `LOG_MAX_FILES` (8, the active file included, so 64 MiB per component, LG-24), `LOG_MAX_LINE_BYTES` (16 KiB, below the file bound by a compile-time check, LG-23), and `LOG_DEFAULT_LEVEL` (`INFO`). `LOG_BUFFER_LINES` (1024) bounds the writer queue, so it holds at most `LOG_BUFFER_MAX_BYTES` (16 MiB), also checked at compile time.

## Files and rotation

A component owns exactly `<component>.jsonl`, the active file, and `<component>.<k>.jsonl` for `k` in `1..LOG_MAX_FILES`, with `1` the newest rotated file (LG-1). Before a line would grow the active file past `LOG_FILE_MAX_BYTES`, the file at index `LOG_MAX_FILES - 1` is deleted, the others shift up one index from oldest to newest, and a fresh active file starts (LG-9 to LG-11). No other file in the directory is ever renamed or deleted.

`init` creates the directory when absent (LG-2). The directory is created `0700` and files `0600`; an existing directory or any owned file, rotated ones included, that others can access or that is a symbolic link fails startup with `log.permissions` or `log.symlink` (LG-3, LG-17, LG-18). On Unix the writer also opens files with `O_NOFOLLOW`. A restart appends to the active file and counts its size (LG-4); a torn last line a crash left is cut first, so no object spans lines (LG-5, LG-21).

## Non-blocking writer and drop policy

A logging thread formats the event, bounds it, and hands the line to a bounded channel of `LOG_BUFFER_LINES` lines; one writer thread owns the file and flushes whenever the channel runs empty. When the channel is full, the new line is dropped at once: logging never waits for the disk. Lines are also dropped after the guard is dropped, and dropped lines are not counted. Dropping the guard, or `LogGuard::stop`, waits at most `LOG_STOP_WAIT` (2 s) for the writer to flush; a stuck output, such as a full stdout pipe nobody reads, is abandoned with its unflushed lines so the component still exits. A write error after start is reported once on stderr and never stops the component (LG-13): a failed write is cut back to the last whole line and its batch is dropped; a failed open after rotation drops lines until a later open succeeds; a failed delete or rename stops rotation for the rest of the process and drops lines that would pass the file bound, so a persisting fault never deletes more history.

## Installation

`init` installs the global `tracing` default and returns a `LogGuard`. `init_stdout` installs the same subscriber, line bound, and drop policy but writes the JSON lines to stdout, for a component given no log directory (`lattice-relay` without `--log-dir`, RB-4 of `docs/specs/operations/04-relay.md`); a failed stdout write is reported once on stderr and never stops the component (LG-13). A second call in the same process fails with `InitError::AlreadyInitialized` (`log.already_initialized`) before touching any file, and the first installation keeps running. Component names are 1 to 32 characters of `[a-z0-9-]` starting with a letter (`log.component`); other I/O failures are `log.io`. Redaction (LG-14 to LG-16) is the callers' duty: this crate writes what it is given.

## Dependencies

`tracing-subscriber` (features `fmt`, `json`, `std`) formats the lines; `serde_json`, already one of its dependencies, re-renders oversized ones. `libc` (Unix only, already in the lockfile) supplies the `O_NOFOLLOW` flag. `tracing-appender` is not used: its rolling appender rotates by time only, so it cannot bound files by size, and the size-bounded writer here needs only a bounded `std` channel and one thread.
