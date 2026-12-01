# AGENTS.md — latticed-proc

Adds to the root `AGENTS.md`. These rules override it in this directory.

- Frozen daemon. It never restarts for upgrades. Changes here are rare and reviewed.
- Upgrades replace its own image: on `Upgrade{path}` it checks the new binary, then `execve`s it with the same pid, children and PTY masters (D60, `docs/architecture/14-proc-state.md`).
- Dependencies: `lattice-proc-ipc`, `lattice-proc-state`, `rustix`, std. Nothing else. Dev-dependencies: `proptest` only. CI checks it (`scripts/check-proc-deps.sh`).
- Sync, single-threaded, `poll`-based. No async runtime, no networking, no VT parsing.
- It knows nothing about apps. `Open` takes opaque meta; `Spawn` takes opaque argv, env, cwd and names a journal.
- Journals and the process table live in `lattice-proc-state` regions, never on its heap. The heap holds only the fd and pid tables, client buffers, fan-out cursors and pending input.
- Budget: this crate + `lattice-proc-ipc` ≤ 2,500 lines, tests excluded.
- `unsafe`: exactly one `#[allow(unsafe_code)]`, on the `sys` module (PTY `pre_exec`, taking over fds inherited through `execve`); each `unsafe` block has a `// SAFETY:` comment.
- The journal core (`lattice-proc-state` › `core`) is in `.rules/verification.md` scope: proptest state machine, resume proptest, upgrade integration test.
