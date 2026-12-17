//! Anchored filesystem provider regression tests for special files, symlink
//! races, mkdir ordering, and root rename refusal.

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::time::Duration;

use lattice_wasm_engine::{FsScopePath, RawFsProvider};
use lattice_wasm_runtime::{FsError, OpenMode, RelPath, SeekWhence};
use rustix::fs::{Mode, OFlags, mkfifoat, open, openat};
use tempfile::TempDir;

use super::TokioFsProvider;

fn fixture_root() -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().canonicalize().expect("canonical root");
    (dir, root)
}

fn scope(root: &Path, path: &str) -> FsScopePath {
    let rel = RelPath::try_new(path).expect("valid relative path");
    let name = path.rsplit('/').next().unwrap_or_default().to_owned();
    FsScopePath::try_new_named(root.to_path_buf(), rel, name).expect("valid scope")
}

fn make_fifo(root: &Path, name: &str) {
    let dir = open(
        root,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .expect("open root dir");
    mkfifoat(&dir, name, Mode::RUSR | Mode::WUSR).expect("create fifo");
}

#[tokio::test]
async fn async_fs_open_and_read_text_refuse_fifo_without_blocking() {
    let (_dir, root) = fixture_root();
    make_fifo(&root, "pipe");
    let provider = TokioFsProvider::new(Vec::new());
    let dir = open(
        &root,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .expect("open root dir");
    let writer_dir = dir.try_clone().expect("clone dir fd");
    let _writer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        if let Ok(fd) = openat(
            &writer_dir,
            "pipe",
            OFlags::WRONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        ) {
            drop(fd);
        }
    });
    for mode in [OpenMode::Read, OpenMode::Write, OpenMode::ReadWrite] {
        let result = tokio::time::timeout(
            Duration::from_millis(100),
            provider.open(scope(&root, "pipe"), mode),
        )
        .await;
        let error = result.expect("fifo open must not block").err();
        assert_eq!(error, Some(FsError::Denied), "case=mode:{mode:?}");
    }
    let read = tokio::time::timeout(
        Duration::from_millis(100),
        provider.read_text(scope(&root, "pipe")),
    )
    .await
    .expect("read_text must not block");
    assert_eq!(read.err(), Some(FsError::Denied), "case=read_text");
    std::fs::create_dir(root.join("dir")).expect("dir");
    let directory = provider
        .read_text(scope(&root, "dir"))
        .await
        .expect_err("directory read_text fails");
    assert_eq!(directory, FsError::Io, "case=read_text-dir");
}

#[tokio::test]
async fn async_fs_mkdir_parents_terminal_symlink_returns_exists() {
    let (_dir, root) = fixture_root();
    std::fs::write(root.join("target.txt"), b"x").expect("target");
    std::fs::create_dir(root.join("realdir")).expect("dir");
    symlink("target.txt", root.join("link")).expect("terminal symlink");
    symlink("realdir", root.join("dirlink")).expect("dir symlink");
    let provider = TokioFsProvider::new(Vec::new());
    let terminal = provider
        .mkdir(scope(&root, "link"), true)
        .await
        .expect_err("existing terminal symlink");
    assert_eq!(terminal, FsError::Exists);
    let non_terminal = provider
        .mkdir(scope(&root, "dirlink/sub"), true)
        .await
        .expect_err("non-terminal symlink component");
    assert_eq!(non_terminal, FsError::Denied);
}

#[tokio::test]
async fn async_fs_rename_refuses_scope_roots() {
    let (_dir, root) = fixture_root();
    std::fs::write(root.join("file.txt"), b"x").expect("file");
    let provider = TokioFsProvider::new(Vec::new());
    let root_scope = FsScopePath::try_new_named(root.clone(), RelPath::root(), String::new())
        .expect("root scope");
    let file_scope = scope(&root, "file.txt");
    for (from, to, overwrite) in [
        (root_scope.clone(), root_scope.clone(), true),
        (file_scope.clone(), root_scope.clone(), true),
    ] {
        let result = provider.rename(from.clone(), to.clone(), overwrite).await;
        assert!(
            matches!(result, Err(FsError::Denied)),
            "case=from:{} to:{} result={result:?}",
            from.relative().as_str(),
            to.relative().as_str()
        );
    }
}

#[tokio::test]
async fn async_fs_handle_recheck_refuses_terminal_symlink_swap_and_missing_path() {
    let (_dir, root) = fixture_root();
    std::fs::write(root.join("held.txt"), b"abcdef").expect("held");
    std::fs::hard_link(root.join("held.txt"), root.join("alias.txt")).expect("hardlink");
    let provider = TokioFsProvider::new(Vec::new());
    let held_scope = scope(&root, "held.txt");
    let mut file = provider
        .open(held_scope.clone(), OpenMode::Read)
        .await
        .expect("open held");
    assert_eq!(file.read(2).await.expect("read"), b"ab");

    std::fs::remove_file(root.join("held.txt")).expect("remove held");
    symlink("alias.txt", root.join("held.txt")).expect("swap symlink");
    let swapped = file.read(2).await;
    assert!(
        matches!(swapped, Err(FsError::Denied)),
        "case=swapped-symlink result={swapped:?}"
    );
    let _ = file
        .seek(0, SeekWhence::Start)
        .await
        .expect_err("dead handle stays denied");
    assert!(matches!(file.read(1).await, Err(FsError::Denied)));

    let (_dir2, root2) = fixture_root();
    std::fs::write(root2.join("gone.txt"), b"x").expect("gone");
    let gone_scope = scope(&root2, "gone.txt");
    let provider2 = TokioFsProvider::new(Vec::new());
    let mut gone = provider2
        .open(gone_scope, OpenMode::Read)
        .await
        .expect("open gone");
    std::fs::remove_file(root2.join("gone.txt")).expect("remove gone");
    let missing = gone.read(1).await;
    assert!(
        matches!(missing, Err(FsError::Denied)),
        "case=missing-path result={missing:?}"
    );
}
