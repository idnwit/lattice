//! `lattice-files` unit tests.

use super::*;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lattice-files-{name}-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn uid() -> u32 {
    rustix::process::getuid().as_raw()
}

/// specs/features/settings.md, Invariant 3: only the `flock` holder writes.
#[test]
fn config_writes_are_serialized() {
    let root = scratch("serial");
    let dir = root.join("worker");
    let lock = DirLock::acquire(&dir, uid()).unwrap();
    assert!(
        matches!(DirLock::acquire(&dir, uid()), Err(LockError::Locked)),
        "a second writer is refused while the first holds the lock"
    );
    let file = dir.join("config.toml");
    lock.write_atomic(&file, b"name = \"a\"\n").unwrap();
    drop(lock);
    let again = DirLock::acquire(&dir, uid()).unwrap();
    again.write_atomic(&file, b"name = \"b\"\n").unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), b"name = \"b\"\n");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn two_concurrent_locks_leave_one_holder() {
    let root = scratch("race");
    let dir = root.join("worker");
    let wins: Vec<bool> = std::thread::scope(|s| {
        let tries: Vec<_> = (0..8)
            .map(|_| s.spawn(|| DirLock::acquire(&dir, uid())))
            .collect();
        // Keep every lock alive until all threads are done.
        let locks: Vec<_> = tries.into_iter().map(|t| t.join().unwrap()).collect();
        locks.iter().map(Result::is_ok).collect()
    });
    assert_eq!(wins.iter().filter(|w| **w).count(), 1, "wins={wins:?}");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_symlink_or_a_dir_of_another_user_is_refused() {
    let root = scratch("unsafe");
    let real = root.join("real");
    std::fs::create_dir(&real).unwrap();
    let link = root.join("worker");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert!(matches!(
        DirLock::acquire(&link, uid()),
        Err(LockError::Unsafe(_))
    ));
    let other = uid().wrapping_add(1);
    assert!(matches!(
        DirLock::acquire(&real, other),
        Err(LockError::Unsafe(_))
    ));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_missing_dir_is_created_private_and_files_are_0600() {
    use std::os::unix::fs::PermissionsExt;
    let root = scratch("create");
    let dir = root.join("worker");
    let lock = DirLock::acquire(&dir, uid()).unwrap();
    let mode = std::fs::metadata(&dir).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    let file = dir.join("config.toml");
    assert_eq!(read_or_empty(&file).unwrap(), b"");
    lock.write_atomic(&file, b"x").unwrap();
    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    std::fs::remove_dir_all(root).unwrap();
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// specs/core/01-connectivity.md, Files: writes in flight never share a temporary file.
#[test]
fn writes_in_flight_get_unique_temporary_names() {
    let dir = scratch("unique");
    let file = dir.join("decks");
    let first = write_tmp(&file, b"first\n").unwrap();
    let second = write_tmp(&file, b"second\n").unwrap();
    assert_ne!(first.path(), second.path());
    assert_eq!(std::fs::read(first.path()).unwrap(), b"first\n");
    first.commit().unwrap();
    second.commit().unwrap();
    assert_eq!(
        std::fs::read(&file).unwrap(),
        b"second\n",
        "the last rename wins"
    );
    assert_eq!(names(&dir), ["decks"], "no temporary file left");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_dropped_temporary_file_is_removed_and_the_target_stays() {
    let dir = scratch("dropped");
    let file = dir.join("decks");
    write_atomic(&file, b"old\n").unwrap();
    let tmp = write_tmp(&file, b"new\n").unwrap();
    assert!(tmp.path().exists());
    drop(tmp);
    assert_eq!(std::fs::read(&file).unwrap(), b"old\n");
    assert_eq!(names(&dir), ["decks"]);
    std::fs::remove_dir_all(dir).unwrap();
}

/// A leftover of a crash keeps its name and mode; the next write never reuses it.
#[test]
fn a_leftover_temporary_file_is_skipped_never_reused() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("leftover");
    let file = dir.join("config.toml");
    let leftover = dir.join(format!(".config.toml.{}.0.tmp", std::process::id()));
    std::fs::write(&leftover, b"junk").unwrap();
    std::fs::set_permissions(&leftover, std::fs::Permissions::from_mode(0o644)).unwrap();
    write_atomic(&file, b"x").unwrap();
    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(std::fs::read(&leftover).unwrap(), b"junk", "never reused");
    std::fs::remove_dir_all(dir).unwrap();
}

/// Characterization: pins the behaviour of the old `decks_file` copy; it passed there too.
#[test]
fn a_write_into_a_missing_dir_fails_and_leaves_nothing() {
    let dir = scratch("missing");
    let file = dir.join("gone").join("decks");
    assert!(write_atomic(&file, b"x").is_err());
    assert!(!file.exists());
    assert!(names(&dir).is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

/// specs/core/01-connectivity.md, Files: the lock holder removes crash leftovers of any pid, and
/// nothing else.
#[test]
fn stale_temporary_files_are_removed_under_the_lock() {
    let root = scratch("stale");
    let dir = root.join("worker");
    let lock = DirLock::acquire(&dir, uid()).unwrap();
    let stale = [
        ".config.toml.1.0.tmp",
        ".decks.99999.63.tmp",
        ".a.b.123.4.tmp",
    ];
    let kept = [
        "config.toml",
        ".hidden",
        "x.tmp",
        ".decks.tmp",
        ".decks.1.x.tmp",
        "..1.0.tmp",
    ];
    for name in stale.iter().chain(kept.iter()) {
        std::fs::write(dir.join(name), b"x").unwrap();
    }
    assert_eq!(lock.remove_stale_tmp(&dir).unwrap(), stale.len());
    let mut want: Vec<String> = kept.iter().map(|n| (*n).to_owned()).collect();
    want.sort();
    assert_eq!(names(&dir), want);
    assert_eq!(lock.remove_stale_tmp(&dir.join("missing")).unwrap(), 0);
    std::fs::remove_dir_all(root).unwrap();
}

/// specs/core/01-connectivity.md, Files: a `FileLock` waits for the one held, in this process too.
#[test]
fn a_file_lock_waits_for_the_holder() {
    let dir = scratch("file-lock");
    let path = dir.join(".settings.toml.lock");
    let held = FileLock::exclusive(&path).unwrap();
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let waiter = std::thread::spawn({
        let path = path.clone();
        move || {
            let _lock = FileLock::exclusive(&path).unwrap();
            tx.send(()).unwrap();
        }
    });
    let early = rx.recv_timeout(std::time::Duration::from_millis(200));
    assert!(early.is_err(), "no lock while held");
    drop(held);
    rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
    waiter.join().unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}
