# lattice-files

Private data dirs: the exclusive dir lock and atomic file writes under it.

## Responsibilities

- Lock a data dir so only one process writes it: one `latticed` per `worker/` dir, one deck per
  `deck/` dir (`docs/specs/core/00-system-model.md` › rules 1–2).
- Write files atomically (`docs/specs/features/settings.md` › rule 34; `docs/specs/core/01-connectivity.md` › Files).
- Clean up temporary files that crashed writers left behind.

Shared by `latticed`, the `lattice` CLI, the worker host, the deck host and the deck.

Not responsible for:

- File formats or which files exist. The owning crates parse and lay out their files.
- Async I/O, sockets or a runtime. The only I/O is sync `std` and `flock`.

## Design

- [`DirLock`]: the exclusive `flock` on a private dir, released on drop.
  [`DirLock::acquire`] creates the dir and missing parents with mode 0700, refuses a symlink or
  a dir of another user, opens it with `O_NOFOLLOW`, then locks without waiting.
- [`DirLock::write_atomic`] writes under the lock. Taking `&self` proves the caller holds it.
- [`write_atomic`]: temporary file (mode 0600), sync, rename, dir sync. [`write_tmp`] and
  [`TmpFile::commit`] split it for a writer that checks the target before the rename.
- [`DirLock::remove_stale_tmp`]: removes `.<name>.<pid>.<n>.tmp` leftovers. Call it right after
  [`DirLock::acquire`].
- [`FileLock`]: the exclusive `flock` on a lock file, waited for, released on drop. It
  serializes one process's read-modify-writes of a file, across its threads too: each
  [`FileLock::exclusive`] opens the lock file anew.
- [`read_or_empty`]: a missing file reads as empty.

## Usage

```rust,no_run
use std::path::Path;
use lattice_files::{DirLock, read_or_empty};

let dir = Path::new("/tmp/lattice-example/worker");
let lock = DirLock::acquire(dir, 501)?;
lock.remove_stale_tmp(dir)?;
let file = dir.join("config.toml");
let old = read_or_empty(&file)?;
lock.write_atomic(&file, &old)?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

## Errors

- [`LockError::Locked`]: another process holds the lock.
- [`LockError::Unsafe`]: the path is a symlink, not a dir, or owned by another user.
- [`LockError::Io`]: creating, opening or locking failed.
- Writes return `std::io::Error`. Before the rename the old file stays. A failed dir sync comes
  after the rename: the new file may be in place, but its durability is not confirmed.

## Invariants

- Temporary names are unique: each is created with `O_EXCL`, and a name in use moves on to the
  next `n`. Writes in flight never share a temporary file.
- A failed write leaves no temporary file. A [`TmpFile`] dropped without commit is removed.
