//! Anchored filesystem provider regression tests for special files, symlink
//! races, mkdir ordering, and root rename refusal.

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use std::time::Duration;

use lattice_wasm_engine::{AsyncFsHost, FsScopePath, RawFsProvider};
use lattice_wasm_runtime::{
    AccessMode, CapabilityResource, FsError, OpenMode, RelPath, ResourceLevel, SeekWhence,
};
#[cfg(target_os = "linux")]
use rustix::fs::{Mode, OFlags, open, openat};
use tempfile::TempDir;

use super::TokioFsProvider;
use crate::PolicyFsHost;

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

#[cfg(target_os = "linux")]
fn make_fifo(root: &Path, name: &str) {
    let dir = open(
        root,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .expect("open root dir");
    rustix::fs::mkfifoat(&dir, name, Mode::RUSR | Mode::WUSR).expect("create fifo");
}

#[cfg(target_os = "linux")]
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

/// Readings tried before a filesystem total counts as unsettled.
#[cfg(target_os = "linux")]
const ORACLE_ATTEMPTS: usize = 100;

#[cfg(target_os = "linux")]
fn root_scope(root: &Path) -> FsScopePath {
    FsScopePath::try_new_named(root.to_path_buf(), RelPath::root(), String::new())
        .expect("valid root scope")
}

/// Compares one reading with the kernel total of `root`.
///
/// Pooled filesystems such as ZFS resize `f_blocks` while other processes
/// write, so a reading counts only when the total is equal before and after it.
#[cfg(target_os = "linux")]
async fn assert_usage_matches_oracle(
    provider: &TokioFsProvider,
    root: &Path,
    target: &FsScopePath,
    name: &str,
) {
    let kernel_total = || {
        let stat = rustix::fs::statvfs(root).expect("statvfs oracle");
        stat.f_blocks * stat.f_frsize
    };
    for _ in 0..ORACLE_ATTEMPTS {
        let before = kernel_total();
        let usage = tokio::time::timeout(Duration::from_secs(1), provider.statvfs(target.clone()))
            .await
            .unwrap_or_else(|_| panic!("case={name} statvfs blocked"))
            .unwrap_or_else(|error| panic!("case={name} error={error:?}"));
        if before != kernel_total() {
            continue;
        }
        assert_eq!(usage.total(), before, "case={name}");
        assert!(usage.used() <= usage.total(), "case={name}");
        return;
    }
    panic!("case={name} filesystem total never settled");
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn fs_69_71_statvfs_reports_file_dir_root_and_fifo_without_blocking() {
    let (_dir, root) = fixture_root();
    std::fs::write(root.join("file.txt"), b"x").expect("file");
    std::fs::create_dir(root.join("dir")).expect("dir");
    make_fifo(&root, "pipe");
    let provider = TokioFsProvider::new(Vec::new());
    for (name, target) in [
        ("root", root_scope(&root)),
        ("file", scope(&root, "file.txt")),
        ("dir", scope(&root, "dir")),
        ("fifo", scope(&root, "pipe")),
    ] {
        assert_usage_matches_oracle(&provider, &root, &target, name).await;
    }
    let missing = provider.statvfs(scope(&root, "missing")).await;
    assert_eq!(missing.err(), Some(FsError::NotFound), "case=missing");
}

#[tokio::test]
async fn fs_62_fs_71_statvfs_follows_links_and_denies_escape_loops_and_denied_objects() {
    let (_dir, root) = fixture_root();
    let outside_dir = tempfile::tempdir().expect("outside tempdir");
    let outside = outside_dir
        .path()
        .canonicalize()
        .expect("canonical outside");
    std::fs::write(outside.join("outside.txt"), b"x").expect("outside file");
    std::fs::write(root.join("inside.txt"), b"x").expect("inside file");
    symlink(outside.join("outside.txt"), root.join("escape")).expect("escape link");
    symlink("inside.txt", root.join("inside-link")).expect("inside link");
    symlink("loop", root.join("loop")).expect("loop link");
    std::fs::create_dir(root.join("blocked")).expect("blocked dir");
    std::fs::write(root.join("blocked/hidden.txt"), b"x").expect("blocked file");
    let provider = TokioFsProvider::new(vec![root.join("blocked")]);
    assert!(provider.statvfs(scope(&root, "inside-link")).await.is_ok());
    assert_eq!(
        provider.statvfs(scope(&root, "escape")).await.err(),
        Some(FsError::Denied),
        "case=escape"
    );
    assert_eq!(
        provider.statvfs(scope(&root, "loop")).await.err(),
        Some(FsError::Denied),
        "case=loop"
    );
    assert_eq!(
        provider
            .statvfs(scope(&root, "blocked/hidden.txt"))
            .await
            .err(),
        Some(FsError::Denied),
        "case=denied-object"
    );
    let global_root = Path::new("/");
    let proc_scope = FsScopePath::try_new_named(
        global_root.to_path_buf(),
        RelPath::try_new("proc/self").expect("rel"),
        "self".to_owned(),
    )
    .expect("global root scope");
    let generic = TokioFsProvider::new(Vec::new());
    let usage = generic
        .statvfs(proc_scope)
        .await
        .expect("statvfs under root scope");
    let oracle = rustix::fs::statvfs("/proc/self").expect("proc statvfs oracle");
    assert_eq!(
        usage.total(),
        oracle.f_blocks * oracle.f_frsize,
        "case=root-scope-total"
    );
    assert!(usage.used() <= usage.total(), "case=root-scope-used");
}

#[tokio::test]
async fn fs_69_statvfs_checked_arithmetic_overflow_is_io() {
    assert!(super::meta::usage_from_counts(10, 4, 4096).is_ok());
    let usage = super::meta::usage_from_counts(10, 4, 4096).expect("valid usage");
    assert_eq!(usage.total(), 40_960);
    assert_eq!(usage.used(), 24_576);
    assert_eq!(
        super::meta::usage_from_counts(u64::MAX, 0, 2),
        Err(FsError::Io)
    );
    assert_eq!(super::meta::usage_from_counts(10, 11, 1), Err(FsError::Io));
}

fn fs_resource(level: ResourceLevel, target: &str, access: AccessMode) -> CapabilityResource {
    CapabilityResource::try_new("fs", level, target.to_owned(), access).expect("valid fs resource")
}

#[tokio::test]
async fn perm_17_policy_statvfs_requires_statvfs_grant_and_root_prefix() {
    let root_grant = PolicyFsHost::new(
        TokioFsProvider::new(Vec::new()),
        vec![fs_resource(ResourceLevel::Global, "/", AccessMode::Statvfs)],
        None,
    );
    let root_usage = root_grant
        .statvfs("/".to_owned())
        .await
        .expect("root statvfs grant");
    assert!(root_usage.total() > 0, "case=root-total");
    let proc_usage = root_grant
        .statvfs("/proc/self".to_owned())
        .await
        .expect("root prefix statvfs grant");
    let proc_oracle = rustix::fs::statvfs("/proc/self").expect("proc statvfs oracle");
    assert_eq!(
        proc_usage.total(),
        proc_oracle.f_blocks * proc_oracle.f_frsize,
        "case=proc-total"
    );
    assert!(proc_usage.used() <= proc_usage.total(), "case=proc-used");
    assert_eq!(
        root_grant
            .statvfs("/missing-lattice-test".to_owned())
            .await
            .err(),
        Some(FsError::NotFound),
        "case=missing-after-grant"
    );
    for access in [AccessMode::Read, AccessMode::Write, AccessMode::ReadWrite] {
        let policy = PolicyFsHost::new(
            TokioFsProvider::new(Vec::new()),
            vec![fs_resource(ResourceLevel::Global, "/proc", access)],
            None,
        );
        assert_eq!(
            policy.statvfs("/proc".to_owned()).await.err(),
            Some(FsError::Denied),
            "case=grant:{access:?}"
        );
    }
    let proc_grant = PolicyFsHost::new(
        TokioFsProvider::new(Vec::new()),
        vec![fs_resource(
            ResourceLevel::Global,
            "/proc",
            AccessMode::Statvfs,
        )],
        None,
    );
    assert!(
        proc_grant.statvfs("/proc/self".to_owned()).await.is_ok(),
        "case=prefix-match"
    );
    assert_eq!(
        proc_grant.statvfs("/etc".to_owned()).await.err(),
        Some(FsError::Denied),
        "case=prefix-miss"
    );
}

#[tokio::test]
async fn fs_73_exact_proc_self_grant_reads_own_process_only() {
    let policy = PolicyFsHost::new(
        TokioFsProvider::new(Vec::new()),
        vec![fs_resource(
            ResourceLevel::Global,
            "/proc/self/mountinfo",
            AccessMode::Read,
        )],
        None,
    );
    let text = policy
        .read_text("/proc/self/mountinfo".to_owned())
        .await
        .expect("own mountinfo is readable");
    let oracle = std::fs::read_to_string("/proc/self/mountinfo").expect("mountinfo oracle");
    assert_eq!(text, oracle);
    let own = format!("/proc/{}/mountinfo", std::process::id());
    for path in ["/proc/self/environ", "/proc/1/mountinfo", own.as_str()] {
        assert_eq!(
            policy.read_text(path.to_owned()).await.err(),
            Some(FsError::Denied),
            "case={path}"
        );
    }
    let denied = PolicyFsHost::new(
        TokioFsProvider::new(vec![PathBuf::from(own)]),
        vec![fs_resource(
            ResourceLevel::Global,
            "/proc/self/mountinfo",
            AccessMode::Read,
        )],
        None,
    );
    assert_eq!(
        denied
            .read_text("/proc/self/mountinfo".to_owned())
            .await
            .err(),
        Some(FsError::Denied),
        "case=denied-object-applies-after-resolution"
    );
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
