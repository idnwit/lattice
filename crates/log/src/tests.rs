use crate::init::build;
use crate::limits::Limits;
use crate::naming::Component;
use crate::rotate::RotatingFile;
use crate::{InitError, Stderr};
use std::fs;
use std::path::Path;

const COMPONENT: &str = "relay";

fn component() -> Component {
    Component::try_new(COMPONENT).unwrap()
}

fn limits(max_file_bytes: u64, max_files: usize) -> Limits {
    Limits {
        max_file_bytes,
        max_files,
        ..Limits::DEFAULT
    }
}

/// A fixed-width line `NNNN\n` (5 bytes) carrying its sequence number.
fn line(seq: usize) -> Vec<u8> {
    format!("{seq:04}\n").into_bytes()
}

/// Sequence numbers in one file, in file order.
fn seqs(path: &Path) -> Vec<usize> {
    fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|l| l.parse().unwrap())
        .collect()
}

/// Our files that exist, oldest first, probing past any bound a test uses.
fn our_files(dir: &Path) -> Vec<std::path::PathBuf> {
    let c = component();
    let mut found: Vec<_> = (0..32)
        .map(|k| c.path(dir, k))
        .filter(|p| p.exists())
        .collect();
    found.reverse();
    found
}

fn write_seqs(file: &mut RotatingFile, range: std::ops::Range<usize>) {
    for seq in range {
        file.write_line(&line(seq)).unwrap();
    }
    file.flush().unwrap();
}

#[test]
fn the_active_file_rotates_before_passing_the_size_bound() {
    let dir = tempfile::tempdir().unwrap();
    // 4 lines of 5 bytes fit in 20 bytes; the 5th rotates.
    let mut file = RotatingFile::open(dir.path(), component(), limits(20, 8)).unwrap();
    write_seqs(&mut file, 0..10);
    let files = our_files(dir.path());
    assert_eq!(files.len(), 3);
    for path in &files {
        assert!(
            fs::metadata(path).unwrap().len() <= 20,
            "path={}",
            path.display()
        );
    }
    // Conservation: nothing is lost or reordered while under the file-count bound.
    let all: Vec<usize> = files.iter().flat_map(|p| seqs(p)).collect();
    assert_eq!(all, (0..10).collect::<Vec<_>>());
}

#[test]
fn a_line_longer_than_the_bound_goes_alone_to_a_fresh_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut file = RotatingFile::open(dir.path(), component(), limits(8, 8)).unwrap();
    file.write_line(b"a\n").unwrap();
    file.write_line(b"0123456789abcdef\n").unwrap();
    file.write_line(b"b\n").unwrap();
    file.flush().unwrap();
    let contents: Vec<String> = our_files(dir.path())
        .iter()
        .map(|p| fs::read_to_string(p).unwrap())
        .collect();
    assert_eq!(contents, ["a\n", "0123456789abcdef\n", "b\n"]);
}

#[test]
fn the_deck_component_names_and_retains_its_own_files() {
    let dir = tempfile::tempdir().unwrap();
    let deck = Component::try_new("lattice-deck").unwrap();
    let mut file = RotatingFile::open(dir.path(), deck.clone(), limits(20, 3)).unwrap();
    write_seqs(&mut file, 0..30);
    let files: Vec<_> = (0..3).map(|k| deck.path(dir.path(), k)).collect();
    assert!(files.iter().all(|path| path.exists()), "case=three-files");
    assert!(!deck.path(dir.path(), 3).exists(), "case=retention-cap");
    assert_eq!(
        files[0].file_name().unwrap(),
        "lattice-deck.jsonl",
        "case=active-name"
    );
    assert_eq!(
        files[1].file_name().unwrap(),
        "lattice-deck.1.jsonl",
        "case=rotated-name"
    );
    let kept: Vec<usize> = [2, 1, 0]
        .iter()
        .flat_map(|&index| seqs(&deck.path(dir.path(), index)))
        .collect();
    assert_eq!(kept, (20..30).collect::<Vec<_>>(), "case=newest-kept");
}

#[test]
fn rotation_keeps_at_most_max_files_and_deletes_the_oldest() {
    let dir = tempfile::tempdir().unwrap();
    let mut file = RotatingFile::open(dir.path(), component(), limits(20, 3)).unwrap();
    write_seqs(&mut file, 0..50);
    let files = our_files(dir.path());
    assert_eq!(files.len(), 3);
    assert!(!component().path(dir.path(), 3).exists());
    // The kept lines are exactly the newest ones, contiguous and in order.
    let kept: Vec<usize> = files.iter().flat_map(|p| seqs(p)).collect();
    let first = *kept.first().unwrap();
    assert!(first > 0, "the oldest lines are deleted");
    assert_eq!(kept, (first..50).collect::<Vec<_>>());
}

#[test]
fn a_restart_appends_to_the_active_file_and_counts_its_size() {
    let dir = tempfile::tempdir().unwrap();
    let mut file = RotatingFile::open(dir.path(), component(), limits(20, 8)).unwrap();
    write_seqs(&mut file, 0..3);
    drop(file);
    let mut file = RotatingFile::open(dir.path(), component(), limits(20, 8)).unwrap();
    write_seqs(&mut file, 3..6);
    let files = our_files(dir.path());
    // 0..4 fill the first file across the restart; 4 and 5 go to the next one.
    assert_eq!(files.len(), 2);
    assert_eq!(seqs(&files[0]), [0, 1, 2, 3]);
    assert_eq!(seqs(&files[1]), [4, 5]);
}

#[test]
fn rotation_never_touches_foreign_files() {
    let dir = tempfile::tempdir().unwrap();
    // Names next to the owned pattern: a glob-style delete would catch them.
    let foreign = [
        "notes.txt",
        "relay.9.jsonl",
        "relay.3.jsonl",
        "relay.0.jsonl",
        "relay.x.jsonl",
        "relay.1.jsonl.bak",
        "relay.jsonl.bak",
        "relay-old.jsonl",
        "relayx.1.jsonl",
        "worker.jsonl",
        "worker.1.jsonl",
        "relay.log",
    ];
    for name in foreign {
        fs::write(dir.path().join(name), name).unwrap();
    }
    let mut file = RotatingFile::open(dir.path(), component(), limits(20, 3)).unwrap();
    write_seqs(&mut file, 0..50);
    for name in foreign {
        let got = fs::read_to_string(dir.path().join(name)).unwrap();
        assert_eq!(got, name, "case={name}");
    }
}

#[test]
fn component_names_are_validated() {
    let cases = [
        ("relay", true),
        ("latticed", true),
        ("deck-2", true),
        ("a", true),
        ("abcdefghijklmnopqrstuvwxyz012345", true),
        ("abcdefghijklmnopqrstuvwxyz0123456", false),
        ("", false),
        ("2deck", false),
        ("-deck", false),
        ("Deck", false),
        ("../etc", false),
        ("a/b", false),
        ("a.b", false),
        ("a b", false),
    ];
    for (name, ok) in cases {
        assert_eq!(Component::try_new(name).is_ok(), ok, "case={name}");
    }
}

#[test]
fn an_invalid_component_fails_before_touching_the_directory() {
    let dir = tempfile::tempdir().unwrap();
    let logs = dir.path().join("logs");
    let err = build(&logs, "../x", Stderr::Off, Limits::DEFAULT, 8)
        .err()
        .unwrap();
    assert!(matches!(err, InitError::Component));
    assert_eq!(err.code(), "log.component");
    assert!(!logs.exists());
}

/// A temporary directory the pipeline accepts as a log directory (LG-17).
fn owner_only_tempdir() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    }
    dir
}

fn emit_through_pipeline(dir: &Path, events: impl FnOnce()) {
    emit_with_limits(dir, Limits::DEFAULT, events);
}

fn emit_with_limits(dir: &Path, limits: Limits, events: impl FnOnce()) {
    let (dispatch, guard) = build(dir, COMPONENT, Stderr::Off, limits, 64).unwrap();
    tracing::dispatcher::with_default(&dispatch, events);
    drop(dispatch);
    // Dropping the guard flushes every accepted line.
    drop(guard);
}

fn json_lines(path: &Path) -> Vec<serde_json::Value> {
    fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn lines_are_json_with_timestamp_level_target_and_message() {
    let dir = owner_only_tempdir();
    emit_through_pipeline(dir.path(), || {
        tracing::info!(target: "lattice_test", peers = 3, "relay started");
        tracing::debug!("below the default level");
    });
    let lines = json_lines(&component().path(dir.path(), 0));
    assert_eq!(lines.len(), 1);
    let line = &lines[0];
    assert_eq!(line["level"], "INFO");
    assert_eq!(line["target"], "lattice_test");
    assert_eq!(line["fields"]["message"], "relay started");
    assert_eq!(line["fields"]["peers"], 3);
    assert!(line.get("truncated").is_none());
    let timestamp = line["timestamp"].as_str().unwrap();
    assert!(
        timestamp.ends_with('Z') && timestamp.contains('T') && timestamp.contains('.'),
        "timestamp={timestamp}"
    );
}

#[test]
fn logs_survive_a_restart_of_the_pipeline() {
    let dir = owner_only_tempdir();
    emit_through_pipeline(dir.path(), || tracing::info!("first run"));
    emit_through_pipeline(dir.path(), || tracing::warn!("second run"));
    let lines = json_lines(&component().path(dir.path(), 0));
    let messages: Vec<&str> = lines
        .iter()
        .map(|l| l["fields"]["message"].as_str().unwrap())
        .collect();
    assert_eq!(messages, ["first run", "second run"]);
}

#[test]
fn files_are_named_after_the_component_with_jsonl() {
    let dir = Path::new("/logs");
    assert_eq!(component().path(dir, 0), Path::new("/logs/relay.jsonl"));
    assert_eq!(component().path(dir, 3), Path::new("/logs/relay.3.jsonl"));
}

#[test]
fn the_bounds_follow_lg_23_and_lg_24() {
    use crate::limits::{LOG_BUFFER_LINES, LOG_BUFFER_MAX_BYTES};
    use crate::limits::{LOG_FILE_MAX_BYTES, LOG_MAX_FILES, LOG_MAX_LINE_BYTES};
    assert_eq!(LOG_FILE_MAX_BYTES, 8 * 1024 * 1024);
    assert_eq!(LOG_MAX_FILES, 8);
    assert!(u64::try_from(LOG_MAX_LINE_BYTES).unwrap() < LOG_FILE_MAX_BYTES);
    // The writer queue's worst case is stated, not open-ended.
    assert_eq!(LOG_BUFFER_MAX_BYTES, 16 * 1024 * 1024);
    assert!(LOG_BUFFER_LINES.checked_mul(LOG_MAX_LINE_BYTES).unwrap() <= LOG_BUFFER_MAX_BYTES);
}

const SMALL_LINE: usize = 512;

fn emit_bounded(events: impl FnOnce()) -> Vec<String> {
    let dir = owner_only_tempdir();
    let limits = Limits {
        max_line_bytes: SMALL_LINE,
        ..Limits::DEFAULT
    };
    emit_with_limits(dir.path(), limits, events);
    let text = fs::read_to_string(component().path(dir.path(), 0)).unwrap();
    text.split_inclusive('\n').map(str::to_owned).collect()
}

#[test]
fn an_oversized_event_is_truncated_and_marked() {
    let cases: [(&str, String); 3] = [
        ("ascii", "x".repeat(10_000)),
        ("escapes", "\"\\\n".repeat(3_000)),
        ("multibyte", "é漢🦀".repeat(2_000)),
    ];
    for (name, text) in cases {
        let lines = emit_bounded(|| tracing::warn!(detail = %text, "{}", text));
        assert_eq!(lines.len(), 1, "case={name}");
        let line = &lines[0];
        assert!(line.len() <= SMALL_LINE, "case={name} len={}", line.len());
        assert!(line.ends_with('\n'), "case={name}");
        let value: serde_json::Value = serde_json::from_str(line).unwrap();
        assert_eq!(value["truncated"], true, "case={name}");
        assert_eq!(value["level"], "WARN", "case={name}");
        let message = value["fields"]["message"].as_str().unwrap();
        assert!(text.starts_with(message), "case={name}");
    }
}

#[test]
fn an_event_with_many_fields_stays_within_the_line_bound() {
    let lines = emit_bounded(|| {
        tracing::info!(
            a = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            b = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            c = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
            d = "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd",
            e = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee",
            f = "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
            g = 1234567890_u64,
            "many fields"
        );
    });
    assert_eq!(lines.len(), 1);
    assert!(lines[0].len() <= SMALL_LINE, "len={}", lines[0].len());
    let value: serde_json::Value = serde_json::from_str(&lines[0]).unwrap();
    assert_eq!(value["truncated"], true);
}

#[test]
fn a_restart_drops_a_torn_last_line_before_appending() {
    let dir = tempfile::tempdir().unwrap();
    let active = component().path(dir.path(), 0);
    fs::write(&active, "{\"a\":1}\n{\"tor").unwrap();
    let mut file = RotatingFile::open(dir.path(), component(), limits(1024, 8)).unwrap();
    write_seqs(&mut file, 0..1);
    assert_eq!(fs::read_to_string(&active).unwrap(), "{\"a\":1}\n0000\n");
}

#[test]
fn a_failed_reopen_after_rotation_drops_lines_and_keeps_history() {
    let dir = tempfile::tempdir().unwrap();
    // 4 lines per file: after 0..12, .2 = 0..4, .1 = 4..8, active = 8..12.
    let mut file = RotatingFile::open(dir.path(), component(), limits(20, 4)).unwrap();
    write_seqs(&mut file, 0..12);
    // Line 12 rotates and the fresh active file fails to open, then 13 and 14 fail to.
    file.faults.fail_opens = 3;
    for seq in 12..18 {
        let result = file.write_line(&line(seq)).and_then(|()| file.flush());
        assert_eq!(result.is_ok(), seq >= 15, "seq={seq}");
    }
    let c = component();
    assert_eq!(seqs(&c.path(dir.path(), 3)), [0, 1, 2, 3]);
    assert_eq!(seqs(&c.path(dir.path(), 2)), [4, 5, 6, 7]);
    assert_eq!(seqs(&c.path(dir.path(), 1)), [8, 9, 10, 11]);
    assert_eq!(seqs(&c.path(dir.path(), 0)), [15, 16, 17]);
}

#[test]
fn a_failed_write_is_truncated_back_to_the_last_whole_line() {
    let dir = tempfile::tempdir().unwrap();
    let mut file = RotatingFile::open(dir.path(), component(), limits(1024, 4)).unwrap();
    write_seqs(&mut file, 0..2);
    file.faults.short_write = Some(3);
    assert!(
        file.write_line(&line(2))
            .and_then(|()| file.flush())
            .is_err()
    );
    let active = component().path(dir.path(), 0);
    assert_eq!(fs::read_to_string(&active).unwrap(), "0000\n0001\n");
    write_seqs(&mut file, 3..4);
    assert_eq!(seqs(&active), [0, 1, 3]);
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn build_code(dir: &Path) -> Result<(), &'static str> {
        build(dir, COMPONENT, Stderr::Off, Limits::DEFAULT, 8)
            .map(drop)
            .map_err(|err| err.code())
    }

    #[test]
    fn the_log_dir_and_files_are_owner_only() {
        let root = tempfile::tempdir().unwrap();
        let logs = root.path().join("logs");
        let mut file = RotatingFile::open(&logs, component(), limits(20, 8));
        assert!(file.is_err(), "the writer never creates the directory");
        build_code(&logs).unwrap();
        assert_eq!(mode(&logs), 0o700);
        assert_eq!(mode(&component().path(&logs, 0)), 0o600);
        file = RotatingFile::open(&logs, component(), limits(20, 8));
        write_seqs(file.as_mut().unwrap(), 0..10);
        for k in 0..2 {
            assert_eq!(mode(&component().path(&logs, k)), 0o600, "index={k}");
        }
    }

    #[test]
    fn a_log_dir_or_file_with_loose_permissions_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let logs = root.path().join("logs");
        fs::create_dir(&logs).unwrap();
        fs::set_permissions(&logs, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(build_code(&logs), Err("log.permissions"));
        fs::set_permissions(&logs, fs::Permissions::from_mode(0o700)).unwrap();
        let active = component().path(&logs, 0);
        fs::write(&active, "").unwrap();
        fs::set_permissions(&active, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(build_code(&logs), Err("log.permissions"));
    }

    #[test]
    fn a_rotated_file_with_loose_permissions_or_a_symlink_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let logs = root.path().join("logs");
        build_code(&logs).unwrap();
        let rotated = component().path(&logs, 3);
        fs::write(&rotated, "").unwrap();
        fs::set_permissions(&rotated, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(build_code(&logs), Err("log.permissions"));
        fs::remove_file(&rotated).unwrap();
        let target = root.path().join("elsewhere");
        fs::write(&target, "keep").unwrap();
        symlink(&target, &rotated).unwrap();
        assert_eq!(build_code(&logs), Err("log.symlink"));
        assert_eq!(fs::read_to_string(&target).unwrap(), "keep");
    }

    #[test]
    fn the_writer_never_follows_a_symlinked_active_file() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("elsewhere");
        fs::write(&target, "keep").unwrap();
        symlink(&target, component().path(root.path(), 0)).unwrap();
        assert!(RotatingFile::open(root.path(), component(), limits(20, 3)).is_err());
        assert_eq!(fs::read_to_string(&target).unwrap(), "keep");
    }

    #[test]
    fn a_symlinked_log_dir_or_file_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let real = root.path().join("real");
        fs::create_dir(&real).unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o700)).unwrap();
        let linked_dir = root.path().join("logs");
        symlink(&real, &linked_dir).unwrap();
        assert_eq!(build_code(&linked_dir), Err("log.symlink"));

        let target = real.join("elsewhere");
        fs::write(&target, "keep").unwrap();
        symlink(&target, component().path(&real, 0)).unwrap();
        assert_eq!(build_code(&real), Err("log.symlink"));
        assert_eq!(fs::read_to_string(&target).unwrap(), "keep");
    }
}
