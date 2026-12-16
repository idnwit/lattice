# 14 — Proc state and in-place upgrade (L0 worker)

Status: historical pre-greenfield design reference — archived design reference, not normative. Where this doc conflicts with [../specs/](../specs/), the specs win. Former status: Proposed (D60). All numbers are proposed.
Owns: how `latticed-proc` stores its journals and process table (`lattice-proc-state`), and how a new `latticed-proc` binary takes over a running one without ending a process. Amends 04-worker.md › Journal (storage only; the journal model is unchanged) and specs/features/settings.md rule 57. Keeps D11: `latticed-proc` still never restarts; it replaces its own image.

## Summary

Today a new `latticed-proc` runs only after a restart, and a restart ends every process (D11). So a fix to the frozen daemon never reaches a running worker.
This RFC moves the daemon's state out of its heap into one shared memory region per journal, and lets the daemon `execve` the new binary. `execve` keeps the PID, the children, and every fd without `FD_CLOEXEC`. The new image maps the regions again and goes on.
Measured (2026-12, C probe of the exact sequence): macOS 15.1 (`shm_open`) and Ubuntu 24.04, Linux 7.0 (`memfd_create`): same PID after `execve`, region bytes intact, PTY master reads and writes, `waitpid` reaps the child.
`latticed-proc` reports its build version. An install whose `latticed-proc` build version equals the running one does not touch it.
That version is the daemon's own crate version plus the commit (rules 20–22, D62). On `stable`, a release that does not change the daemon leaves it running untouched. On `dev` every commit changes the `+<sha>`, so every `dev` install upgrades the daemon in place.

## Options

| Option | Why not / why |
|---|---|
| A. Upgrade only when idle, at reboot, or by a session-ending restart | Simplest, but a long-lived worker never gets the fix |
| B1. Serialize the state to a file, then `execve` | No `unsafe`, but copies up to N × budget at every upgrade, and the state dies with a crash |
| B2. **State in shared memory regions, then `execve`** (chosen) | No copy; the region layout is the one frozen contract; the core is sans-IO over `&mut [u8]` |
| C. Two daemons side by side, old one drains | `latticed` routes to several daemons; one service unit cannot keep the old one alive |
| A DB library (LMDB/`heed`, `redb`, `sled`) | C dependency or file I/O B-trees; we need a few append-only rings, not a key-value store. `rustix` already has `shm`, `memfd_create`, `mmap` |

## Brick: `lattice-proc-state`

A leaf in the `hosts/proc` composite (`crates/hosts/proc/state`). Used only by `latticed-proc`. Dependencies: `rustix`, std. One crate, four modules:

| Module | Role |
|---|---|
| `core` | Sans-IO. Region layout, header, meta, process table, chunks, offsets, `Gap`, `Trim`. Works on `&mut [u8]` only |
| `storage` | `trait Storage`: `create(len)`, `bytes(&self) -> &[u8]`, `bytes_mut(&mut self) -> &mut [u8]` |
| `storage::shm` | `Shm`: `mmap(MAP_SHARED)` of a sized fd; `Shm::open(fd)` (after `execve`, length from `fstat`) and `Shm::fd()`. Linux: `memfd_create`; macOS: `shm_open` + `shm_unlink` at once. The crate's only `unsafe` item: `mmap`, `munmap` and the slice over the mapping, one `#[allow(unsafe_code)]`, each block with `// SAFETY:` |
| `storage::heap` | `Vec<u8>`; tests and proptest |
| `lib` | `ProcState<S: Storage>` = core + storage: `create`, `resume(fd)`, `append`, `read`, `trim`, process table calls |

1. `core` never does I/O and never sees an fd. `storage::shm` never parses bytes.
2. `latticed-proc` uses `ProcState<Shm>` and keeps no journal bytes or process table on its heap. Its remaining jobs: spawn, poll, IPC, fan-out, upgrade.
3. Crate budget: a line budget, tests excluded, like every crate of the frozen daemon ([.rules/architecture.md](../../.rules/architecture.md) › Budgets).

## Region layout

One region per journal, created at `Open`, never resized (macOS cannot grow a `shm_open` object; measured: the second `ftruncate` fails). Freed at `Drop` (`munmap` + close). macOS rounds the object up to whole pages, so a region may be longer than its layout.

```
Header    magic "LATPROC\0", layout_version u16, proc slot count, chunk size, N, meta_len,
          budget, start_off, start_pos, end_off, write_pos, lo_seq, journal id (the iid)
Meta      meta_len opaque bytes (from Open)
Procs     PROC_SLOTS × { used, proc id, pid, master fd | none, cols, rows, exit status | live }
Chunks    N slots of CHUNK bytes: { seq, first_off, first_pos, raw_len, stored_len, codec u8, data }
```

Integers are little-endian. `*_pos` count bytes of the encoded entry stream; stream position `pos` lives in chunk `pos / (CHUNK − 32)`, slot `seq mod N`. `first_off` and `first_pos` locate the first entry that starts in a chunk (none: a chunk inside one long entry); reads binary-search them. `lo_seq` is the oldest chunk kept.

| Name | Value (proposed) | Meaning |
|---|---|---|
| `LAYOUT_VERSION` | 1 | Bumped only with a migration in the new binary |
| `CHUNK` | 64 KiB | One chunk slot, header included |
| `PROC_SLOTS` | 64 | Processes per journal, exited ones included until `Drop` |
| Fixed part | header + meta + process table, rounded up to 16 KiB | The region before the chunks; whole pages on both OSes |
| `N` | `floor((budget − fixed part) / CHUNK)` | Chunk slots of a journal. `Open` fails (`proc.budget`) when `N < 2`: the minimum budget is the fixed part + 2 chunks, 144 KiB for meta up to 14 KiB |
| `MAX_BUDGET` | 256 MiB | `Open` with more fails (`proc.budget`) |

4. The budget is the hard memory limit of the whole region: header, meta, process table and chunks fit in `budget` bytes. When the region is full, the oldest entries drop first, gradually; a subscriber behind them gets `Gap{new_start}`. Chunks are internal to `lattice-proc-state`: nothing outside it depends on them.
5. Offsets count raw entry bytes, as today (04-worker.md › Journal rules 2–4). `Gap`, `Trim` and `Subscribe{from_off}` keep their meaning.
6. Hot and cold: the newest chunk is hot (raw, appended in place). A full hot chunk becomes cold and a new hot chunk takes the oldest free slot. With no free slot, the oldest cold chunk is dropped; `start_off` moves to the first entry that starts in a kept chunk, and a subscriber behind it gets `Gap{new_start}`.
7. `codec`: `0` = raw. `1` = lz4 is reserved for phase 2; a full hot chunk is then compressed as it turns cold. Phase 1 writes only `0`, so phase 2 needs no layout change.
8. An entry may span chunks. Entry encoding inside the chunk stream: `kind u8, proc u64, len u32, bytes`; `proc` is the wire `ProcId`. `Exit` bytes are `u8` (0 code, 1 signal) and `i32`; it keeps its journal size of 8 (04-worker.md › Journal sizing). An `Out` longer than the journal can hold keeps only its last bytes, at their stream offset, and drops every older entry.
9. A `Spawn` into a journal with no free proc slot fails with `Error{spawn_failed, "proc.slots"}`, an `Open` with a budget below the minimum or above `MAX_BUDGET` with `Error{malformed, "proc.budget"}`: v1 error codes only, so a v1 client reads them.
10. Pages are touched on write only, so an idle journal costs little memory. `Trim` frees the chunk slots wholly before `upto` for reuse. TBD: also return their pages to the OS (`madvise`)?

## Upgrade

```
install.sh                 latticed-proc (old image, pid P)        new binary
 rename new binaries ──►   (the old one stays as latticed-proc.prev)
 latticed-proc upgrade ──► Hello (compare Hello.proc_version with --version),
                           Upgrade{path} over the socket
                           run `path --check-layout 1` ──────────► exit 0
                           clear FD_CLOEXEC on listen fd, regions, masters
                           execve(path, --resume <listen fd> <region fds>)
                           ════ same pid P, new image ════
                           open regions, rebuild tables, poll
 ◄── Hello{proc_version = new} (the upgrade command waits for it, 10 s)
 systemctl/launchctl restart latticed   (rule 57; it reconnects and replays)
```

11. `latticed-proc --version` prints `latticed-proc <version>`, its build version (rule 20). `Reply::Hello` adds an optional tag `proc_version` (string) with the same build version. Older daemons omit it; `latticed` and the upgrade command read that as "unknown, older".
12. Same version: the installer does nothing to `latticed-proc`. The installer runs `latticed-proc upgrade` whenever the daemon runs ([specs/features/settings.md](../specs/features/settings.md) rule 57), so a rerun retries a failed upgrade. The command compares `Hello.proc_version` with its own build version, the whole string, and stops when they are equal. A build of another commit differs in its `+<sha>`, so it upgrades. `upgrade --force` upgrades anyway: local builds without a sha share a version.
13. Different version: `latticed-proc upgrade`, run from the new binary, sends `Hello`, then `Upgrade{path}` (new request type, feature bit `UPGRADE`; v1 messages do not change). `path` is the new binary's absolute path. It then waits up to 10 s for a `Hello` with the new version. The socket is per user and `0600`; any same-user client may upgrade. Exit status: 0 upgraded or equal, 1 failed (the old daemon still serves), 2 the daemon has no `UPGRADE` feature, 3 no daemon answers.
14. The daemon checks first: it runs `path --check-layout <LAYOUT_VERSION>` as a child, 5 s timeout. Exit 0 means the new binary reads this layout. A relative `path` or a failed check answers `Error{upgrade, "proc.upgrade: <reason>"}` (a new error code, sent only in answer to `Upgrade`) and the daemon keeps running. No process is touched.
15. Then the daemon answers `Upgrading`, sends each client its queued replies (up to 1 s each) and closes it, clears `FD_CLOEXEC` on the listen socket, every region fd and every PTY master, and calls `execve(path, ["latticed-proc", "--resume", listen, regions…])` with its own environment. `execve` keeps the PID and the children. PTY input still queued in the old image is dropped. If `execve` fails, the old image sets `FD_CLOEXEC` again and keeps serving; the failed `execve` leaves `SIGPIPE` at its default, so the daemon writes to clients with `MSG_NOSIGNAL` (Linux) or on `SO_NOSIGPIPE` sockets (macOS).
16. `--resume`: the new image checks everything on duplicate fds first: the listen socket, every region (`ProcState::resume`: magic, `LAYOUT_VERSION`, sizes, positions; one region per journal), and the PTY master numbers in the process tables (never stdio, an argument fd or another master). Only then it closes the inherited originals, takes over the masters, sets `FD_CLOEXEC` again, rebuilds its fd and pid tables, and polls. New process ids continue after the highest id still recorded, so an id of a journal dropped before the upgrade may come back. Exits that happened during the switch are reaped by the next poll (no `SIGCHLD` handler, as today).
17. A region that fails the check: the image `execve`s `latticed-proc.prev` (kept by the installer beside the new binary) with the same arguments; the checks touched no inherited fd. `latticed-proc.prev` itself never falls back. If that fails too, the daemon exits; its processes lose their master and get `SIGHUP`. Rule 14 makes this path rare.
18. Client connections do not survive. `latticed` sees its proc connection end and exits; its service restarts it (rule 55); restart recovery (`List`, `Subscribe`, replay) rebuilds the runners. The installer also restarts `latticed` (rule 57).
19. Installer exit status: `0` when the upgrade answered `Hello` with the new version; otherwise it prints `latticed-proc kept running the old version: <reason>` and exits `0` (the old daemon still serves). A daemon without `UPGRADE` gets the First upgrade message below.

## Version

20. `latticed-proc` has its own version, as every crate has (D62): `version` in `bins/latticed-proc/Cargo.toml`, `X.Y.Z`. It started at `1.0.0`. Its build version is `X.Y.Z+<sha>`, where `<sha>` is `LATTICE_BUILD_SHA`: the first 12 hex digits of the commit, set by CI for every build. A build without it, such as a local `cargo build`, has the plain `X.Y.Z`.
21. release-plz bumps it like every crate: for a change to `bins/latticed-proc/`, and for a release of `lattice-proc-ipc` or `lattice-proc-state` (and through `lattice-proc-ipc`, `lattice-proc-wire`). Nobody bumps it by hand. TBD: a change that reaches the daemon only through the root `Cargo.toml` or `Cargo.lock` (a `rustix` bump) gets no release-plz bump; how should such a change release `latticed-proc`?
22. Each release tags `latticed-proc-vX.Y.Z` and ships `latticed-proc-<target>.tar.gz` alone. The rolling `stable` and `dev` releases carry it beside the other binaries ([specs/features/settings.md](../specs/features/settings.md) › Install).

## First upgrade

The daemons running today (`PROTOCOL_VERSION` 1, no `UPGRADE` feature) cannot `execve`. Their first replacement still needs a restart that ends sessions. The installer prints the current message (rule 57) for them. Every later upgrade is in place.

## Verification

- `core` is in `.rules/verification.md` scope: a proptest state machine against the pre-D60 heap journal (kept verbatim in `lattice-proc-state`'s tests) as the model, with `codec` 0. The model runs with the region's data capacity as its budget. On every step: the region is at most `budget` bytes; the kept range is at most `budget` bytes; same `end_off`; from `start_off` on the same entries as the model (oldest dropped first, a suffix of what the model keeps); `Gap` exactly below `start_off`; `start_off` on an entry boundary. An internal property of the crate checks that every untrimmed entry in the newest `N − 1` chunks stays.
- `resume` proptest: any region written by `create` + operations reads back equal after `open` from its bytes.
- Integration test (both OSes): spawn `cat` through the daemon, write, `Upgrade` to the same binary, then the same pid, the same journal range, and `Input` still echoes.
- CI runs on Linux; the macOS run is manual until CI has macOS.

## Rules this changes

- `.rules/architecture.md`: `latticed-proc` may use `lattice-proc-ipc`, `lattice-proc-state`, `rustix`; `lattice-proc-state` only `rustix` (later: `lattice-proc-ipc` only `lattice-proc-wire`). `scripts/check-proc-deps.sh` and `deny.toml` follow. Crates with `unsafe`: `latticed-proc`, `lattice-app-guest`, `lattice-proc-state` (one `#[allow(unsafe_code)]` item each; `latticed-proc`'s also takes over the fds inherited through `execve`). Budget: `lattice-proc-state` has its own line budget.
- `bins/latticed-proc/AGENTS.md`: the same list; the daemon may `execve` itself on `Upgrade`; release-plz bumps its own version (rule 21, D62).
- `.rules/engineering.md` › Commits and PRs: versions are never bumped by hand, `latticed-proc`'s included (rules 20–22, D62).
- 04-worker.md › Journal: storage moves to regions; rule 6 ("journals live in memory") still holds; sizing rows follow rules 4–8 here.
- specs/features/settings.md rule 57: re-install upgrades `latticed-proc` in place when its build version differs (rules 11–19).

## Open

- TBD: phase 2, lz4 (`lz4_flex`, safe mode): measure the ratio on real terminal and agent output first.
- TBD: should `latticed` survive a proc reconnect instead of exiting (rule 18)? Exiting reuses restart recovery and adds no code.
