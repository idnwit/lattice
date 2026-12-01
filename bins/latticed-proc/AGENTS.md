# AGENTS.md — latticed-proc

Adds to the root `AGENTS.md`. These rules override it in this directory.

- Frozen daemon. It never restarts for upgrades. Changes here are rare and reviewed.
- Own version, not the workspace's: `version` in `Cargo.toml`. Bump it by hand with every change to this crate or to `crates/hosts/proc/` (`lattice-proc-wire`, `lattice-proc-ipc`, `lattice-proc-state`; any file but `*.md`, tests included). An equal version is never upgraded, so an unbumped change never reaches a running worker. CI checks it (`scripts/check-proc-version.sh`). release-plz never touches it (`docs/architecture/14-proc-state.md` rules 20–22).
- Upgrades replace its own image: on `Upgrade{path}` it checks the new binary, then `execve`s it with the same pid, children and PTY masters (D60, `docs/architecture/14-proc-state.md`).
- Dependencies: `lattice-proc-ipc` (and through it `lattice-proc-wire`), `lattice-proc-state`, `rustix`, std. Nothing else. Dev-dependencies: `proptest` only. CI checks it (`scripts/check-proc-deps.sh`).
- Sync, single-threaded, `poll`-based. No async runtime, no networking, no VT parsing.
- It knows nothing about apps. `Open` takes opaque meta; `Spawn` takes opaque argv, env, cwd and names a journal.
- Journals and the process table live in `lattice-proc-state` regions, never on its heap. The heap holds only the fd and pid tables, client buffers, fan-out cursors and pending input.
- Budget: this crate ≤ 1,500 lines, tests excluded; `lattice-proc-wire`, `lattice-proc-ipc` and `lattice-proc-state` have their own (`.rules/architecture.md` › Budgets; CI: `scripts/check-budgets.sh`).
- `unsafe`: exactly one `#[allow(unsafe_code)]`, on the `sys` module (PTY `pre_exec`, taking over fds inherited through `execve`); each `unsafe` block has a `// SAFETY:` comment.
- The journal core (`lattice-proc-state` › `core`) is in `.rules/verification.md` scope: proptest state machine, resume proptest, upgrade integration test.
