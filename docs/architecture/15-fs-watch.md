# 15 — File system watch

Status: draft
Owns: directory and file streams, OS watchers, debounce and overflow, the `files` app model, and the fs resource estimate.
Contract, wire, and confinement: [14-fs.md](14-fs.md). App-facing needs: [../caps/fs.md](../caps/fs.md). Decisions: D59, D63.

## Summary

Each watched directory is one `State` stream; so is each watched file. Subscribers are the watch refcount.
OS events only mark a path dirty. The host re-reads dirty paths after a debounce and emits the diff.

## Watch streams

| Stream | State | Used by |
|---|---|---|
| `prj/<prj>/dir/<id>` | `Map<Name, Entry>`, `truncated`, `missing` | `Fs::dir` |
| `prj/<prj>/file/<id>` | One `Entry`, `missing` | `Fs::file`, `Fs::text`, `FileRef::latest` |

1. `id` = the first 16 bytes of blake3 of the `RelPath`, in hex (proposed).
2. The snapshot holds the real `RelPath`. A reader checks it against the path it asked for.
3. A dir delta changes, adds, or removes single keys (06-apps.md › State).
4. A file stream lets a view follow one file without a listing of up to 5000 entries.
5. A dir state holds the `truncated` flag of the listing cap: 5000 entries (proposed; 14-fs.md › Contract).
6. `Subscribe` to a `prj/*` stream carries `principal`, stamped by the deck host (02-sync.md). The capability that owns the stream checks it before any snapshot: `dev.lattice.fs` for `dir` and `file` streams, `dev.lattice.ports` for `prj/<prj>/ports`.
7. The subscriber count is the watch refcount. The first subscribe adds the OS watch and reads the path.
8. The last unsubscribe removes the OS watch after an idle delay. TBD: idle delay value?
9. Versions follow 06-apps.md › Sync to viewers: boot epoch, delta queue, full state for an old version.
10. A watched path that is deleted or renamed away keeps its stream. State becomes empty with `missing` set; the env gives `Failed(not_found)`.
11. When the path exists again, the next re-read clears `missing`. `Got` recovers by itself (18-capabilities.md).

## OS watchers

One watcher per `latticed` process, shared by every project.

| OS | Backend | Shape |
|---|---|---|
| Linux | inotify | One inotify instance for the whole `latticed`. One non-recursive watch per subscribed directory; a file stream watches its parent directory |
| macOS | FSEvents | One FSEvents stream over all project roots. Events are filtered by the subscribed path set |

1. Linux uses one instance because `fs.inotify.max_user_instances` defaults to 128 per user.
2. macOS uses no kqueue: it needs one open fd per watched path.
3. TBD: what does the worker do when `fs.inotify.max_user_watches` is reached?
4. `notify` is the only watcher dependency; only the worker fs crate reaches it (14-fs.md › Crates).

## Debounce and overflow

1. An OS event only marks its path dirty. It carries no entry data into state.
2. 100 ms (proposed) after the first event of a burst, the host re-reads every dirty path.
3. The host diffs the new result with the state and commits one delta per stream.
4. An overflow marks every subscribed path of that root dirty: inotify `IN_Q_OVERFLOW`, FSEvents `MustScanSubDirs`.
5. A re-read is the only source of truth. A lost event costs latency, never correctness, once the next re-read runs.
6. TBD: does a directory with constant churn (a build output dir) re-list at most once per debounce, or back off?

## The `files` app

1. One `files` instance per project. Every session of that project shares it.
2. The single source of truth for the expanded set is the runner state. The runner persists it to worker KV (../caps/kv.md) and reloads it from KV after a restart.
3. The set is shared across decks: expanding on one deck expands on all (owner decision). A viewer expands through a runner reducer (`cx.app()`).
4. Viewers read the expanded set from runner state, never from KV. They need `Fs::dir` for each expanded directory and read entries from `env`.
5. It is a project-level instance: it has no session (06-apps.md › Instances). The right panel shows it for the selected session's project (specs/06-files-extensions.md).
6. TBD: who creates the `files` instance of a project: the worker at project `create`, or the first deck that opens the panel?

## Resource estimate

Theoretical. To be measured (Bench plan).

| Item | Estimate |
|---|---|
| Guest memory per project (`files` instance) | 1.2–2 MiB (estimate) |
| State per entry | 100 B (estimate) |
| Kernel memory per inotify watch | 1 KiB (estimate) |

Risks:

1. WASM linear memory never shrinks. A large listing keeps its peak. Hence the 5000-entry cap. TBD: recycle the `Store` of an idle instance?
2. The delta queue holds 1024 deltas, counted, not byte-capped. Large deltas can hold much memory. Proposal: a byte cap of 1 MiB per stream (proposed; 06-apps.md › Sync to viewers).
3. The guest text cache is capped at 8 MiB per instance (proposed; ../caps/fs.md).

### Bench plan

1. One `files` instance on the lattice repo, with `target/` expanded, during `cargo build`.
2. Measure: `latticed` RSS, guest memory, deltas per second, wire bytes per second, re-reads per second.
3. Exit: TBD: budget values that pass?

## Invariants

Checks per [.rules/verification.md](../../.rules/verification.md). All planned.

1. After the events stop and one debounce passes, the stream state equals a fresh read. Check: proptest `a_settled_watch_stream_equals_a_fresh_read` on `MemFs`.
2. An overflow loses no change: every subscribed path of the root is re-read. Check: test `an_overflow_rereads_every_watched_path`.
3. The OS watch exists exactly while the stream has subscribers, plus the idle delay. Check: test `the_last_unsubscribe_drops_the_watch_after_idle`.
4. One `latticed` holds at most one inotify instance. Check: test `one_inotify_instance_per_latticed`.
5. A deleted then recreated path goes `missing`, then back to its entries. Check: test `a_recreated_dir_recovers_its_stream`.
6. A `Subscribe` without read scope for its principal gets no snapshot. Check: test `a_subscribe_outside_read_scope_is_refused`.
