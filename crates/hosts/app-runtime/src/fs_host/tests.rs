use std::path::{Path, PathBuf};

use lattice_app_package::ResourcePrefix;
use lattice_wasm_runtime::{
    DIR_LISTING_MAX_ENTRIES, EntryKind, FsError, RelPath, TEXT_READ_MAX_BYTES,
};

use super::ProjectFsHost;

fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().expect("canonical test path")
}

fn prefixes(resources: &[&str]) -> Vec<ResourcePrefix> {
    resources
        .iter()
        .map(|resource| ResourcePrefix::parse(resource).expect("valid resource"))
        .collect()
}

fn host(root: &Path, resources: &[&str], denied: Vec<PathBuf>) -> ProjectFsHost {
    ProjectFsHost::new(Some(canonical(root)), prefixes(resources), denied)
}

fn rel(path: &str) -> RelPath {
    RelPath::try_new(path).expect("valid rel path")
}

#[test]
fn project_bound_reads_stat_and_listing_succeed_without_absolute_paths() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    std::fs::create_dir(root.join("src")).expect("mkdir");
    std::fs::write(root.join("a.txt"), b"hello").expect("write");
    std::fs::write(root.join("src/main.rs"), b"fn main() {}").expect("write");
    let fs = host(root, &["project:"], Vec::new());
    assert_eq!(fs.read_text(&rel("a.txt")).expect("read text"), "hello");
    assert_eq!(
        fs.read_text(&rel("src/main.rs")).expect("nested"),
        "fn main() {}"
    );
    let entry = fs.stat(&rel("a.txt")).expect("stat file");
    assert_eq!(entry.name(), "a.txt");
    assert_eq!(entry.kind(), EntryKind::File);
    assert_eq!(entry.size(), 5);
    assert!(entry.etag().is_some());
    let root_entry = fs.stat(&rel("")).expect("stat root");
    assert_eq!(root_entry.name(), "");
    assert_eq!(root_entry.kind(), EntryKind::Dir);
    assert_eq!(root_entry.etag(), None);
    let listing = fs.read_dir(&rel("")).expect("list root");
    assert!(!listing.truncated());
    let names: Vec<&str> = listing.entries().iter().map(|e| e.name()).collect();
    assert_eq!(names, ["a.txt", "src"]);
    assert!(
        listing
            .entries()
            .iter()
            .all(|entry| !entry.name().contains('/'))
    );
    let dir_entry = fs.stat(&rel("src")).expect("stat dir");
    assert_eq!(dir_entry.kind(), EntryKind::Dir);
    assert_eq!(dir_entry.etag(), None);
}

#[test]
fn resource_prefixes_are_segment_bounded() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    std::fs::create_dir_all(root.join("src")).expect("mkdir");
    std::fs::create_dir_all(root.join("src2")).expect("mkdir");
    std::fs::write(root.join("src/a.txt"), b"a").expect("write");
    std::fs::write(root.join("src2/a.txt"), b"b").expect("write");
    std::fs::write(root.join("other.txt"), b"c").expect("write");
    let fs = host(root, &["project:src"], Vec::new());
    assert_eq!(fs.read_text(&rel("src/a.txt")).expect("inside prefix"), "a");
    assert_eq!(
        fs.read_dir(&rel("src"))
            .expect("dir inside")
            .entries()
            .len(),
        1
    );
    assert_eq!(fs.read_text(&rel("other.txt")), Err(FsError::Denied));
    assert_eq!(fs.read_text(&rel("src2/a.txt")), Err(FsError::Denied));
    assert_eq!(fs.read_dir(&rel("")), Err(FsError::Denied));
    let undeclared = host(root, &[], Vec::new());
    assert_eq!(
        undeclared.read_text(&rel("src/a.txt")),
        Err(FsError::Denied)
    );
}

#[test]
fn missing_paths_invalid_utf8_and_file_errors_map_to_fs_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    std::fs::write(root.join("a.txt"), b"text").expect("write");
    std::fs::write(root.join("bad.bin"), [0xff, 0xfe]).expect("write");
    let fs = host(root, &["project:"], Vec::new());
    assert_eq!(fs.read_text(&rel("missing")), Err(FsError::NotFound));
    assert_eq!(fs.stat(&rel("missing")), Err(FsError::NotFound));
    assert_eq!(fs.read_dir(&rel("missing")), Err(FsError::NotFound));
    assert_eq!(fs.read_text(&rel("bad.bin")), Err(FsError::Io));
    assert_eq!(fs.read_dir(&rel("a.txt")), Err(FsError::Io));
    assert_eq!(fs.read_text(&rel("")), Err(FsError::Io));
}

#[test]
fn worker_mode_without_project_denies_every_call() {
    let fs = ProjectFsHost::new(None, prefixes(&["project:"]), Vec::new());
    assert_eq!(fs.read_dir(&rel("")), Err(FsError::Denied));
    assert_eq!(fs.stat(&rel("a.txt")), Err(FsError::Denied));
    assert_eq!(fs.read_text(&rel("a.txt")), Err(FsError::Denied));
}

#[test]
fn denied_objects_are_refused_and_omitted_from_listings() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let data = root.join("lattice-data");
    let ssh = root.join(".ssh");
    std::fs::create_dir(&data).expect("mkdir");
    std::fs::create_dir(&ssh).expect("mkdir");
    std::fs::write(data.join("secret"), b"secret").expect("write");
    std::fs::write(ssh.join("key"), b"key").expect("write");
    std::fs::write(root.join("ok.txt"), b"ok").expect("write");
    let denied = vec![canonical(&data), canonical(&ssh)];
    let fs = host(root, &["project:"], denied);
    assert_eq!(
        fs.read_text(&rel("lattice-data/secret")),
        Err(FsError::Denied)
    );
    assert_eq!(fs.read_text(&rel(".ssh/key")), Err(FsError::Denied));
    assert_eq!(fs.stat(&rel(".ssh")), Err(FsError::Denied));
    let listing = fs.read_dir(&rel("")).expect("list root");
    let names: Vec<&str> = listing.entries().iter().map(|e| e.name()).collect();
    assert_eq!(names, ["ok.txt"]);
}

#[test]
fn read_text_and_listing_bounds_are_enforced() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    std::fs::write(root.join("big.txt"), vec![b'a'; TEXT_READ_MAX_BYTES + 1]).expect("write");
    std::fs::write(root.join("edge.txt"), vec![b'a'; TEXT_READ_MAX_BYTES]).expect("write");
    for index in 0..=DIR_LISTING_MAX_ENTRIES {
        std::fs::write(root.join(format!("f{index:04}")), b"x").expect("write");
    }
    let fs = host(root, &["project:"], Vec::new());
    assert_eq!(fs.read_text(&rel("big.txt")), Err(FsError::TooLarge));
    let edge = fs.read_text(&rel("edge.txt")).expect("edge text allowed");
    assert_eq!(edge.len(), TEXT_READ_MAX_BYTES);
    let listing = fs.read_dir(&rel("")).expect("truncated listing");
    assert!(listing.truncated());
    assert_eq!(listing.entries().len(), DIR_LISTING_MAX_ENTRIES);
    assert_eq!(listing.entries()[0].name(), "big.txt");
}

#[cfg(unix)]
#[test]
fn symlink_escape_and_root_swap_are_denied() {
    use std::os::unix::fs::symlink;

    let outside = tempfile::tempdir().expect("outside");
    std::fs::write(outside.path().join("secret.txt"), b"secret").expect("write");
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    std::fs::write(root.join("ok.txt"), b"ok").expect("write");
    symlink(outside.path(), root.join("escape-dir")).expect("symlink dir");
    symlink(outside.path().join("secret.txt"), root.join("escape-file")).expect("symlink file");
    let fs = host(root, &["project:"], Vec::new());
    assert_eq!(fs.read_text(&rel("escape-file")), Err(FsError::Denied));
    assert_eq!(fs.read_dir(&rel("escape-dir")), Err(FsError::Denied));
    assert_eq!(
        fs.read_text(&rel("escape-dir/secret.txt")),
        Err(FsError::Denied)
    );
    let link_entry = fs
        .stat(&rel("escape-file"))
        .expect("stat lists symlink without following");
    assert_eq!(link_entry.kind(), EntryKind::Symlink);
    assert_eq!(link_entry.etag(), None);

    let base = tempfile::tempdir().expect("base");
    let project = base.path().join("project");
    let moved = base.path().join("moved");
    std::fs::create_dir(&project).expect("mkdir");
    std::fs::write(project.join("a.txt"), b"a").expect("write");
    let stored = canonical(&project);
    std::fs::rename(&project, &moved).expect("rename");
    symlink(&moved, &project).expect("swap root symlink");
    let swapped = ProjectFsHost::new(Some(stored), prefixes(&["project:"]), Vec::new());
    assert_eq!(swapped.read_text(&rel("a.txt")), Err(FsError::Denied));
    assert_eq!(swapped.read_dir(&rel("")), Err(FsError::Denied));
}

#[cfg(unix)]
#[test]
fn symlink_resolution_checks_root_and_resolved_resource_prefix() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    std::fs::create_dir(root.join("src")).expect("mkdir");
    std::fs::write(root.join("secret.txt"), b"secret").expect("write");
    std::fs::write(root.join("src/ok.txt"), b"ok").expect("write");
    std::fs::write(root.join("src/file.txt"), b"file").expect("write");
    symlink("..", root.join("src/escape")).expect("escape symlink");
    symlink("../../outside-missing", root.join("src/dangling_escape")).expect("dangling");
    symlink(
        "/nonexistent/lattice-fs-dangling",
        root.join("src/dangling_abs"),
    )
    .expect("absolute");
    symlink("ok.txt", root.join("src/link_ok")).expect("in-prefix link");
    symlink("loop_b", root.join("src/loop_a")).expect("loop a");
    symlink("loop_a", root.join("src/loop_b")).expect("loop b");
    symlink("src/file.txt", root.join("back")).expect("root back link");
    symlink("../back", root.join("src/prefix_exit")).expect("prefix exit link");
    let outside = tempfile::tempdir().expect("outside");
    symlink(root.join("src/file.txt"), outside.path().join("back")).expect("outside back");
    symlink(outside.path(), root.join("src/exit_dir")).expect("exit dir link");
    let fs = host(root, &["project:src"], Vec::new());
    assert_eq!(
        fs.read_text(&rel("src/link_ok"))
            .expect("in-prefix link allowed"),
        "ok"
    );
    for (name, got) in [
        (
            "escape-secret",
            fs.read_text(&rel("src/escape/secret.txt")).err(),
        ),
        ("escape-stat", fs.stat(&rel("src/escape/secret.txt")).err()),
        ("escape-dir", fs.read_dir(&rel("src/escape")).err()),
        (
            "dangling-relative",
            fs.read_text(&rel("src/dangling_escape")).err(),
        ),
        (
            "dangling-absolute",
            fs.read_text(&rel("src/dangling_abs")).err(),
        ),
        ("prefix-exit", fs.read_text(&rel("src/prefix_exit")).err()),
        ("symlink-loop", fs.read_text(&rel("src/loop_a")).err()),
        (
            "root-exit-reenter",
            fs.read_text(&rel("src/exit_dir/back")).err(),
        ),
    ] {
        assert_eq!(got, Some(FsError::Denied), "case={name}");
    }
}

#[cfg(unix)]
#[test]
fn denied_objects_recheck_existence_and_resolution_per_call() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().expect("tempdir");
    let root = canonical(dir.path());
    let candidate = root.join(".ssh");
    assert!(!candidate.exists(), "case=absent-at-startup");
    let fs = ProjectFsHost::new(
        Some(root.clone()),
        prefixes(&["project:"]),
        vec![candidate.clone()],
    );
    std::fs::create_dir(root.join("real")).expect("mkdir");
    std::fs::write(root.join("real/secret"), b"secret").expect("write");
    symlink("real", &candidate).expect("create .ssh after startup");
    assert_eq!(
        fs.read_text(&rel("real/secret")),
        Err(FsError::Denied),
        "case=dynamic-canonical-target"
    );
    assert_eq!(
        fs.read_text(&rel(".ssh/secret")),
        Err(FsError::Denied),
        "case=dynamic-raw-path"
    );
    assert_eq!(fs.read_dir(&rel("real")), Err(FsError::Denied));
}

#[cfg(unix)]
#[test]
fn unsupported_kinds_are_omitted_and_stat_returns_io() {
    use std::os::unix::net::UnixListener;

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    std::fs::write(root.join("normal.txt"), b"ok").expect("write");
    let _listener = UnixListener::bind(root.join("sock")).expect("bind unix socket");
    let fifo = root.join("fifo");
    let status = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("run mkfifo");
    assert!(status.success(), "case=mkfifo");
    let fs = host(root, &["project:"], Vec::new());
    let listing = fs.read_dir(&rel("")).expect("list root");
    let names: Vec<&str> = listing.entries().iter().map(|entry| entry.name()).collect();
    assert_eq!(names, ["normal.txt"], "case=omitted unsupported entries");
    assert_eq!(fs.stat(&rel("sock")), Err(FsError::Io), "case=socket stat");
    assert_eq!(fs.stat(&rel("fifo")), Err(FsError::Io), "case=fifo stat");
}

#[cfg(unix)]
#[test]
fn non_utf8_entry_names_are_omitted() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    assert_eq!(
        super::listing_entry_name(std::ffi::OsStr::new("normal.txt")),
        Some("normal.txt".to_owned()),
        "case=utf8"
    );
    assert_eq!(
        super::listing_entry_name(&OsString::from_vec(vec![b'b', 0xff])),
        None,
        "case=non-utf8"
    );
}
